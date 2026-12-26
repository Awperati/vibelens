//! Turns source code into plain-language segments.
//!
//! One walker covers every supported programming language, because their syntax trees name
//! most things alike (`if_statement`, `return_statement`, ...). Whatever it does not know
//! becomes an `unknown` phrase that shows the code itself. It never guesses.

use crate::known;
use crate::lang::Lang;
use crate::words::{Arg, Phrase};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use tree_sitter::{Node, Parser, Point};

/// What a segment does, which decides its colour and its label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Note,
    Setup,
    Blueprint,
    Recipe,
    Event,
    Memory,
    Change,
    Decision,
    Repeat,
    Do,
    Finish,
    Safety,
    Unknown,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Note => "kind_note",
            Kind::Setup => "kind_setup",
            Kind::Blueprint => "kind_blueprint",
            Kind::Recipe => "kind_recipe",
            Kind::Event => "kind_event",
            Kind::Memory => "kind_memory",
            Kind::Change => "kind_change",
            Kind::Decision => "kind_decision",
            Kind::Repeat => "kind_repeat",
            Kind::Do => "kind_do",
            Kind::Finish => "kind_finish",
            Kind::Safety => "kind_safety",
            Kind::Unknown => "kind_unknown",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub kind: Kind,
    /// First and last line, counted from 1.
    pub start: usize,
    pub end: usize,
    pub bytes: Range<usize>,
    pub phrase: Phrase,
    /// The name of a recipe, event or blueprint, for the outline.
    pub name: Option<String>,
    pub children: Vec<Segment>,
}

#[derive(Clone, Debug, Default)]
pub struct Reading {
    pub segments: Vec<Segment>,
    /// Segments in total, and how many of them stayed code.
    pub total: usize,
    pub unknown: usize,
}

impl Reading {
    /// Every segment in reading order, with its depth.
    pub fn flat(&self) -> Vec<(usize, &Segment)> {
        fn walk<'a>(list: &'a [Segment], depth: usize, out: &mut Vec<(usize, &'a Segment)>) {
            for s in list {
                out.push((depth, s));
                walk(&s.children, depth + 1, out);
            }
        }
        let mut out = vec![];
        walk(&self.segments, 0, &mut out);
        out
    }

    /// The smallest segment that covers these lines.
    pub fn covering(&self, start: usize, end: usize) -> Option<&Segment> {
        self.flat()
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| s.start <= start && s.end >= end)
            .min_by_key(|s| s.end - s.start)
    }
}

pub fn read(source: &str, lang: Lang) -> Reading {
    let mut parser = Parser::new();
    let scripts = if lang == Lang::Html { script_ranges(source) } else { vec![] };
    // A page without scripts is all layout, so that is what there is to explain.
    let layout = if lang == Lang::Html && scripts.is_empty() { Some(lang.name()) } else { None };
    if let (Lang::Other(name), _) | (_, Some(name)) = (lang, layout) {
        return counted(crate::outline::read(source, name));
    }
    if lang.grammar().is_none_or(|g| parser.set_language(&g).is_err()) {
        return Reading::default();
    }
    if lang == Lang::Html && parser.set_included_ranges(&scripts).is_err() {
        return Reading::default();
    }
    let Some(tree) = parser.parse(source, None) else {
        return Reading::default();
    };
    let ctx = Ctx {
        src: source,
        lang,
        unity: lang == Lang::CSharp && source.contains("UnityEngine"),
        depth: Cell::new(0),
        known: RefCell::default(),
    };
    let mut segments = ctx.block(tree.root_node());
    if lang == Lang::Html {
        let at = 0..source.lines().next().map_or(0, str::len);
        segments.insert(
            0,
            Segment {
                kind: Kind::Note,
                start: 1,
                end: 1,
                bytes: at,
                phrase: Phrase::new("html_rest"),
                name: None,
                children: vec![],
            },
        );
    }
    counted(segments)
}

fn counted(segments: Vec<Segment>) -> Reading {
    let mut reading = Reading { segments, total: 0, unknown: 0 };
    let (total, unknown) = {
        let flat = reading.flat();
        (flat.len(), flat.iter().filter(|(_, s)| s.kind == Kind::Unknown).count())
    };
    reading.total = total;
    reading.unknown = unknown;
    reading
}

/// Finds the JavaScript between `<script>` tags, skipping data blocks such as JSON.
fn script_ranges(source: &str) -> Vec<tree_sitter::Range> {
    let lower = source.to_ascii_lowercase();
    let mut out = vec![];
    let mut at = 0;
    while let Some(open) = lower[at..].find("<script").map(|i| i + at) {
        let Some(body) = lower[open..].find('>').map(|i| i + open + 1) else { break };
        let Some(close) = lower[body..].find("</script").map(|i| i + body) else { break };
        let tag = &lower[open..body];
        let is_data = tag.contains("json") || tag.contains("importmap") || tag.contains("x-shader");
        if !is_data && !source[body..close].trim().is_empty() {
            out.push(tree_sitter::Range {
                start_byte: body,
                end_byte: close,
                start_point: point_at(source, body),
                end_point: point_at(source, close),
            });
        }
        at = close;
    }
    out
}

fn point_at(source: &str, byte: usize) -> Point {
    let before = &source[..byte];
    let row = before.matches('\n').count();
    let column = byte - before.rfind('\n').map_or(0, |i| i + 1);
    Point { row, column }
}

pub(crate) struct Ctx<'a> {
    pub src: &'a str,
    pub lang: Lang,
    pub unity: bool,
    depth: Cell<usize>,
    /// Values that were worked out already. Conditions look at the same one from several sides,
    /// which would double the work at every level.
    known: RefCell<HashMap<(usize, bool), Arg>>,
}

/// A call, taken apart.
pub(crate) struct Call<'t> {
    /// What the call is made on: `enemy` in `enemy.hit(3)`.
    pub obj: Option<Arg>,
    /// The same, as raw code.
    pub obj_text: String,
    pub name: String,
    pub args: Vec<Node<'t>>,
    /// The type in `GetComponent<Type>()`.
    pub generic: Option<String>,
}

const MAX_DEPTH: usize = 120;

pub(crate) fn name(s: impl Into<String>) -> Arg {
    Arg::Name(s.into())
}

pub(crate) fn p(key: &'static str) -> Phrase {
    Phrase::new(key)
}

fn named<'t>(n: Node<'t>) -> Vec<Node<'t>> {
    (0..n.named_child_count()).filter_map(|i| n.named_child(i as u32)).collect()
}

fn is_comment(n: Node) -> bool {
    matches!(
        n.kind(),
        "comment" | "line_comment" | "block_comment" | "documentation_comment" | "region_start" | "region_end"
    )
}

fn is_block(n: Node) -> bool {
    matches!(n.kind(), "statement_block" | "block" | "compound_statement" | "body")
}

fn is_function(n: Node) -> bool {
    matches!(
        n.kind(),
        "arrow_function"
            | "function_expression"
            | "function"
            | "generator_function"
            | "lambda"
            | "lambda_expression"
            | "closure_expression"
            | "anonymous_method_expression"
    ) || (n.kind() == "function_definition" && n.child_by_field_name("name").is_none())
}

impl<'a> Ctx<'a> {
    pub fn is_script(&self) -> bool {
        matches!(self.lang, Lang::JavaScript | Lang::TypeScript | Lang::Tsx | Lang::Html)
    }

    pub fn text(&self, n: Node) -> &'a str {
        &self.src[n.byte_range()]
    }

    pub fn field<'t>(&self, n: Node<'t>, names: &[&str]) -> Option<Node<'t>> {
        names.iter().find_map(|f| n.child_by_field_name(f))
    }

    fn fields<'t>(&self, n: Node<'t>, field: &str) -> Vec<Node<'t>> {
        (0..n.child_count())
            .filter(|i| n.field_name_for_child(*i) == Some(field))
            .filter_map(|i| n.child(i))
            .filter(|c| c.is_named())
            .collect()
    }

    fn child<'t>(&self, n: Node<'t>, kinds: &[&str]) -> Option<Node<'t>> {
        named(n).into_iter().find(|c| kinds.contains(&c.kind()))
    }

    fn operator(&self, n: Node<'a>) -> &'a str {
        if let Some(op) = self.field(n, &["operator", "op", "operators"]) {
            return self.text(op);
        }
        (0..n.child_count())
            .filter_map(|i| n.child(i))
            .find(|c| !c.is_named() && !matches!(c.kind(), "(" | ")" | "," | ";"))
            .map_or("", |c| self.text(c))
    }

    pub fn code(&self, n: Node) -> Arg {
        Arg::Code(shorten(self.text(n)))
    }

    // ---------------------------------------------------------------- statements

    fn seg(&self, n: Node, kind: Kind, phrase: Phrase, children: Vec<Segment>) -> Segment {
        let text = self.text(n);
        let start_byte = n.start_byte() + (text.len() - text.trim_start().len());
        let end_byte = (n.start_byte() + text.trim_end().len()).max(start_byte);
        let start = n.start_position().row + 1 + self.src[n.start_byte()..start_byte].matches('\n').count();
        let end = start + self.src[start_byte..end_byte].matches('\n').count();
        Segment { kind, start, end, bytes: start_byte..end_byte, phrase, name: None, children }
    }

    fn unknown(&self, n: Node) -> Segment {
        let key = if n.is_error() || n.is_missing() { "broken" } else { "unknown" };
        self.seg(n, Kind::Unknown, p(key).with("x", self.code(n)), vec![])
    }

    /// Reads every statement inside a node.
    pub fn block(&self, n: Node<'a>) -> Vec<Segment> {
        let mut out: Vec<Segment> = vec![];
        for c in named(n) {
            if is_comment(c) {
                self.comment(c, &mut out);
            } else {
                out.extend(self.stmt(c));
            }
        }
        out
    }

    fn comment(&self, n: Node<'a>, out: &mut Vec<Segment>) {
        let words = comment_words(self.text(n));
        if words.is_empty() {
            return;
        }
        // A run of one-line comments is one note.
        if let Some(last) = out.last_mut()
            && last.kind == Kind::Note
            && last.phrase.key == "note"
            && last.end == n.start_position().row
            && let Some((_, Arg::Text(t))) = last.phrase.args.first_mut()
        {
            t.push(' ');
            t.push_str(&words);
            let more = self.seg(n, Kind::Note, p("note"), vec![]);
            last.end = more.end;
            last.bytes.end = more.bytes.end;
            return;
        }
        out.push(self.seg(n, Kind::Note, p("note").with("x", Arg::Text(words)), vec![]));
    }

    /// A body that may be a block or a single statement.
    fn body(&self, n: Option<Node<'a>>) -> Vec<Segment> {
        match n {
            None => vec![],
            Some(b) if is_block(b) => self.block(b),
            Some(b) if b.kind().ends_with("_statement") || b.kind() == "function_call" => self.stmt(b),
            Some(b) => {
                let phrase = p("give").with("x", self.expr(b));
                vec![self.seg(b, Kind::Finish, phrase, vec![])]
            }
        }
    }

    fn stmt(&self, n: Node<'a>) -> Vec<Segment> {
        if self.depth.get() > MAX_DEPTH {
            return vec![self.unknown(n)];
        }
        self.depth.set(self.depth.get() + 1);
        let out = self.stmt_inner(n);
        self.depth.set(self.depth.get() - 1);
        out
    }

    fn stmt_inner(&self, n: Node<'a>) -> Vec<Segment> {
        let one = |kind, phrase| vec![self.seg(n, kind, phrase, vec![])];
        let many = |kind, phrase, children| vec![self.seg(n, kind, phrase, children)];
        match n.kind() {
            _ if n.is_error() => vec![self.unknown(n)],

            // Wrappers that add nothing to read.
            "global_statement" if self.lang == Lang::CSharp => self.block(n),
            "statement_block" | "block" | "compound_statement" | "do_statement"
                if n.child_by_field_name("condition").is_none() =>
            {
                self.block(n)
            }
            "declaration_list"
            | "template_declaration"
            | "linkage_specification"
            | "file_scoped_namespace_declaration" => self.block(n),
            "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif" => {
                let skip = self.field(n, &["condition", "name"]).map(|c| c.id());
                let other = self.field(n, &["alternative"]);
                let mut out = vec![];
                if self.field(n, &["condition"]).is_some_and(|c| self.text(c).trim() == "0") {
                    let mut off = self.seg(n, Kind::Note, p("switched_off"), vec![]);
                    if let Some(o) = other {
                        let end = self.src[..o.start_byte()].trim_end().len().max(off.bytes.start);
                        off.bytes.end = end;
                        off.end = off.start + self.src[off.bytes.clone()].matches('\n').count();
                    }
                    out.push(off);
                } else {
                    for c in named(n).into_iter().filter(|c| Some(c.id()) != skip && other != Some(*c)) {
                        if is_comment(c) {
                            self.comment(c, &mut out);
                        } else {
                            out.extend(self.stmt(c));
                        }
                    }
                }
                out.extend(other.into_iter().flat_map(|o| self.stmt(o)));
                out
            }
            "export_statement" => match self.field(n, &["declaration"]) {
                Some(d) => self.stmt(d),
                None => one(Kind::Setup, p("share").with("x", self.names_in(n))),
            },
            "decorated_definition" | "ambient_declaration" => {
                match self.field(n, &["definition"]).or_else(|| named(n).into_iter().last()) {
                    Some(d) => self.stmt(d),
                    None => vec![self.unknown(n)],
                }
            }
            "labeled_statement" => named(n).into_iter().skip(1).flat_map(|c| self.stmt(c)).collect(),
            "empty_statement"
            | "attribute_item"
            | "inner_attribute_item"
            | "access_specifier"
            | "annotation"
            | "annotations"
            | "hash_bang_line"
            | "attribute_list"
            | "preproc_call"
            | "decorator"
            | "expression_statement"
            | "tool_statement"
            | "identifier"
            | "type_identifier"
                if n.kind() != "expression_statement" && (n.kind() != "identifier" || self.lang == Lang::Cpp) =>
            {
                vec![]
            }

            // Setting things up.
            "import_statement"
            | "import_from_statement"
            | "future_import_statement"
            | "using_directive"
            | "use_declaration"
            | "preproc_include"
            | "extern_crate_declaration" => one(Kind::Setup, self.import(n)),
            "extends_statement" => {
                one(Kind::Setup, p("extends").with("x", self.kind_name(named(n).first().map_or("", |c| self.text(*c)))))
            }
            "class_name_statement" => {
                one(Kind::Setup, p("class_name").with("x", name(self.field(n, &["name"]).map_or("", |c| self.text(c)))))
            }
            "signal_statement" => {
                one(Kind::Setup, p("signal").with("x", name(self.field(n, &["name"]).map_or("", |c| self.text(c)))))
            }
            "namespace_declaration" | "namespace_definition" | "mod_item" | "internal_module" | "module" => {
                let title = self.field(n, &["name"]).map_or("", |c| self.text(c));
                match self.field(n, &["body"]) {
                    Some(b) => many(Kind::Setup, p("group_named").with("x", name(title)), self.block(b)),
                    None => one(Kind::Setup, p("import").with("x", name(title))),
                }
            }
            "global_statement" | "nonlocal_statement" => one(Kind::Setup, p("shared").with("x", self.list(&named(n)))),
            "using_declaration"
            | "alias_declaration"
            | "type_definition"
            | "type_alias_declaration"
            | "type_item"
            | "preproc_function_def"
            | "macro_definition" => {
                let title = self.field(n, &["name", "declarator"]).or_else(|| named(n).into_iter().last());
                one(Kind::Setup, p("nickname").with("x", name(title.map_or("", |c| self.text(c)))))
            }

            // Blueprints.
            "class_declaration"
            | "class_definition"
            | "class_specifier"
            | "struct_specifier"
            | "struct_item"
            | "struct_declaration"
            | "abstract_class_declaration"
            | "record_declaration"
            | "union_item"
            | "interface_declaration"
            | "trait_item"
            | "impl_item"
            | "class" => self.class(n),
            "enum_definition" | "enum_declaration" | "enum_specifier" | "enum_item" => {
                let title = self.field(n, &["name"]).map_or("", |c| self.text(c));
                let items = self.field(n, &["body"]).map(named).unwrap_or_default();
                let items: Vec<Arg> = items
                    .iter()
                    .filter(|c| !is_comment(**c) && c.kind() != "attribute_item")
                    .map(|c| {
                        let label = self.field(*c, &["name", "left"]).unwrap_or(*c);
                        name(self.text(label))
                    })
                    .collect();
                let mut s =
                    self.seg(n, Kind::Blueprint, p("enum").with("x", name(title)).with("items", capped(items)), vec![]);
                s.name = Some(title.to_string());
                vec![s]
            }

            // Recipes.
            "function_definition"
            | "function_declaration"
            | "function_item"
            | "method_definition"
            | "method_declaration"
            | "constructor_declaration"
            | "constructor_definition"
            | "local_function_statement"
            | "generator_function_declaration"
            | "function_signature_item"
            | "method_signature"
            | "abstract_method_signature"
            | "function_signature"
            | "destructor_declaration" => self.function(n),

            // Memory.
            "variable_statement"
            | "const_statement"
            | "const_item"
            | "static_item"
            | "preproc_def"
            | "field_definition"
            | "public_field_definition"
            | "property_signature"
            | "property_declaration"
            | "let_declaration"
            | "lexical_declaration"
            | "variable_declaration"
            | "local_declaration_statement"
            | "field_declaration"
            | "declaration"
            | "event_field_declaration" => self.memory(n),
            "assignment_statement" => {
                let lists: Vec<_> = named(n);
                match lists[..] {
                    [l, r] => self.assign(n, l, "=", Some(r)),
                    _ => vec![self.unknown(n)],
                }
            }

            // Decisions.
            "if_statement" | "if_expression" => {
                let mut chain = self.if_chain(n);
                if self.is_main_guard(n)
                    && let Some(s) = chain.first_mut()
                {
                    (s.kind, s.phrase, s.name) = (Kind::Event, p("ev_main_guard"), Some("main".into()));
                }
                chain
            }
            "switch_statement" | "match_statement" | "match_expression" | "switch_expression" => self.switch(n),
            "guard_statement" => vec![self.unknown(n)],

            // Repeating.
            "for_statement"
            | "for_in_statement"
            | "for_expression"
            | "foreach_statement"
            | "for_range_loop"
            | "for_numeric_statement"
            | "for_generic_statement" => self.for_loop(n),
            "while_statement" | "while_expression" => {
                let body = self.body(self.field(n, &["body"]));
                match self.field(n, &["condition"]) {
                    Some(c) if matches!(strip(self.text(c)), "true" | "True" | "1") => {
                        self.with_else(n, many(Kind::Repeat, p("forever"), body))
                    }
                    Some(c) => self.with_else(n, many(Kind::Repeat, p("while").with("cond", self.cond(c)), body)),
                    None => vec![self.unknown(n)],
                }
            }
            "loop_expression" => many(Kind::Repeat, p("forever"), self.body(self.field(n, &["body"]))),
            "do_statement" | "repeat_statement" => {
                let body = self.body(self.field(n, &["body"]).or_else(|| self.child(n, &["block"])));
                let key = if n.kind() == "repeat_statement" { "until" } else { "do_while" };
                match self.field(n, &["condition"]) {
                    Some(c) => many(Kind::Repeat, p(key).with("cond", self.cond(c)), body),
                    None => vec![self.unknown(n)],
                }
            }

            // Leaving.
            "return_statement" | "return_expression" => {
                let value = named(n).into_iter().find(|c| !is_comment(*c));
                match value {
                    None => one(Kind::Finish, p("finish")),
                    Some(v) if is_function(v) && self.function_body(v).is_some() => {
                        let phrase = p("finish_with").with("x", p("steps_below"));
                        many(Kind::Finish, phrase, self.body(self.function_body(v)))
                    }
                    Some(v) => {
                        let x = if v.kind() == "expression_list" { self.list(&named(v)) } else { self.expr(v) };
                        one(Kind::Finish, p("finish_with").with("x", x))
                    }
                }
            }
            "break_statement" | "break_expression" => one(Kind::Finish, p("break")),
            "continue_statement" | "continue_expression" => one(Kind::Finish, p("continue")),
            "yield_statement" => {
                let value = named(n).into_iter().next();
                if let Some(v) = value
                    && let Some(w) = self.new_call(v).and_then(|c| known::statement(self, &c))
                {
                    return one(Kind::Do, w);
                }
                match value {
                    Some(v) if self.text(v) != "null" => one(Kind::Do, p("yield").with("x", self.expr(v))),
                    Some(_) => one(Kind::Do, p("yield_frame")),
                    None => one(Kind::Finish, p("finish")),
                }
            }
            "pass_statement" => one(Kind::Do, p("nothing_to_do")),

            // Safety.
            "try_statement" => self.try_block(n),
            "throw_statement" | "raise_statement" => match named(n).first() {
                Some(v) => one(Kind::Safety, p("throw").with("x", self.expr(*v))),
                None => one(Kind::Safety, p("throw_again")),
            },
            "assert_statement" => match named(n).first() {
                Some(v) => one(Kind::Safety, p("assert").with("cond", self.cond(*v))),
                None => vec![self.unknown(n)],
            },
            "delete_statement" => one(Kind::Change, p("forget").with("x", self.list(&named(n)))),
            "with_statement" | "using_statement" => {
                let body = self.body(self.field(n, &["body"]));
                let used =
                    self.child(n, &["with_clause", "variable_declaration"]).or_else(|| named(n).into_iter().next());
                match used {
                    Some(u) => many(Kind::Do, p("using").with("x", self.expr(u)), body),
                    None => vec![self.unknown(n)],
                }
            }

            "expression_statement" => match named(n).into_iter().find(|c| !is_comment(*c)) {
                Some(e) => self.expr_stmt(n, e),
                None => vec![],
            },
            _ if n.is_named() => self.expr_stmt(n, n),
            _ => vec![],
        }
    }

    /// An expression that stands alone as a statement. `n` is the statement around it.
    fn expr_stmt(&self, n: Node<'a>, e: Node<'a>) -> Vec<Segment> {
        let one = |kind, phrase| vec![self.seg(n, kind, phrase, vec![])];
        match e.kind() {
            "if_expression"
            | "match_expression"
            | "while_expression"
            | "for_expression"
            | "loop_expression"
            | "return_expression"
            | "break_expression"
            | "continue_expression"
            | "block" => self.stmt(e),
            "unsafe_block" | "async_block" => self.block(e),
            "try_expression" | "parenthesized_expression" | "non_null_expression" if named(e).len() == 1 => {
                self.expr_stmt(n, named(e)[0])
            }
            "assignment"
            | "assignment_expression"
            | "augmented_assignment"
            | "augmented_assignment_expression"
            | "compound_assignment_expr" => {
                let (Some(l), r) = (self.field(e, &["left"]), self.field(e, &["right"])) else {
                    return vec![self.unknown(n)];
                };
                let op = match self.operator(e) {
                    ":" | "" => "=",
                    op => op,
                };
                self.assign(n, l, op, r)
            }
            "update_expression" | "postfix_unary_expression" | "prefix_unary_expression"
                if self.text(e).contains("++") || self.text(e).contains("--") =>
            {
                one(Kind::Change, self.step(e).unwrap_or_else(|| p("unknown").with("x", self.code(e))))
            }
            "unary_expression" if self.text(e).starts_with("delete") => {
                one(Kind::Change, p("forget").with("x", self.list(&named(e))))
            }
            "delete_expression" => one(Kind::Change, p("forget").with("x", self.list(&named(e)))),
            "string" | "string_literal" => {
                // A lone piece of text is a docstring, or Rust's last value.
                if self.lang == Lang::Rust {
                    return one(Kind::Finish, p("finish_with").with("x", self.expr(e)));
                }
                let words = comment_words(self.text(e).trim_matches(|c| c == '"' || c == '\''));
                if words.is_empty() || self.text(e).contains("use strict") {
                    return vec![];
                }
                one(Kind::Note, p("note").with("x", Arg::Text(words)))
            }
            "await_expression" | "await" => {
                let Some(inner) = named(e).into_iter().next() else { return vec![self.unknown(n)] };
                if let Some(s) = known::waiting(self, inner) {
                    return one(Kind::Do, s);
                }
                if let Some(call) = self.call(inner)
                    && let Some(s) = known::statement(self, &call)
                {
                    return one(Kind::Do, s);
                }
                one(Kind::Do, p("await").with("x", self.expr(inner)))
            }
            "yield" | "yield_expression" => match named(e).first() {
                Some(v) => one(Kind::Do, p("yield").with("x", self.expr(*v))),
                None => one(Kind::Do, p("yield_frame")),
            },
            "binary_expression" if self.operator(e) == "<<" && self.lang == Lang::Cpp => {
                let mut parts = vec![];
                let head = self.stream(e, &mut parts);
                if head.ends_with("cout") || head.ends_with("cerr") || head.ends_with("clog") {
                    let parts: Vec<Arg> = parts
                        .into_iter()
                        .filter(|x| !matches!(self.text(*x), "std::endl" | "endl" | "'\\n'" | "\"\\n\""))
                        .map(|x| self.expr(x))
                        .collect();
                    return one(Kind::Do, p("log").with("x", capped(parts)));
                }
                vec![self.unknown(n)]
            }
            "binary_expression" if self.operator(e) == "&&" => {
                // `ready && start()` is an `if` in disguise.
                match (self.field(e, &["left"]), self.field(e, &["right"])) {
                    (Some(l), Some(r)) => {
                        let inside = self.expr_stmt(r, r);
                        vec![self.seg(n, Kind::Decision, p("if").with("cond", self.cond(l)), inside)]
                    }
                    _ => vec![self.unknown(n)],
                }
            }
            _ => {
                if let Some(call) = self.call(e) {
                    return self.call_stmt(n, &call);
                }
                // In Rust the last expression of a block is its answer.
                if self.lang == Lang::Rust && n.kind() != "expression_statement" {
                    let x = self.expr(e);
                    if !matches!(x, Arg::Code(_)) {
                        return one(Kind::Finish, p("finish_with").with("x", x));
                    }
                }
                vec![self.unknown(n)]
            }
        }
    }

    fn call_stmt(&self, n: Node<'a>, call: &Call<'a>) -> Vec<Segment> {
        let inline = call.args.iter().copied().find(|a| is_function(*a) && self.function_body(*a).is_some());
        let children = inline.map(|f| self.body(self.function_body(f))).unwrap_or_default();
        if let Some((kind, phrase)) = known::event_call(self, call) {
            return vec![self.seg(n, kind, phrase, children)];
        }
        if let Some(phrase) = known::statement(self, call) {
            return vec![self.seg(n, Kind::Do, phrase, children)];
        }
        let args: Vec<Arg> = call.args.iter().map(|a| self.arg(*a)).collect();
        let who = name(call.name.clone());
        let phrase = match (&call.obj, args.is_empty()) {
            (None, true) => p("do").with("x", who),
            (None, false) => p("do_with").with("x", who).with("args", capped(args)),
            (Some(o), true) => p("ask").with("obj", o.clone()).with("x", who),
            (Some(o), false) => p("ask_with").with("obj", o.clone()).with("x", who).with("args", capped(args)),
        };
        vec![self.seg(n, Kind::Do, phrase, children)]
    }

    fn stream(&self, mut n: Node<'a>, parts: &mut Vec<Node<'a>>) -> String {
        while n.kind() == "binary_expression"
            && self.operator(n) == "<<"
            && let (Some(l), Some(r)) = (self.field(n, &["left"]), self.field(n, &["right"]))
        {
            parts.push(r);
            n = l;
        }
        parts.reverse();
        self.text(n).to_string()
    }

    fn step(&self, e: Node<'a>) -> Option<Phrase> {
        let x = self.field(e, &["argument"]).or_else(|| named(e).into_iter().next())?;
        let key = if self.text(e).contains("++") { "raise" } else { "lower" };
        Some(p(key).with("a", self.expr(x)).with("b", Arg::Value("1".into())))
    }

    fn assign(&self, n: Node<'a>, l: Node<'a>, op: &str, r: Option<Node<'a>>) -> Vec<Segment> {
        let Some(r) = r else {
            // Python: `health: int` with no value.
            return vec![self.seg(n, Kind::Memory, p("remember").with("a", self.expr(l)), vec![])];
        };
        if op == "=" {
            if is_function(r) {
                return self.named_function(n, self.text(l), r);
            }
            // `x = x + 1` says the same as `x += 1`.
            if let Some((bl, bop, br)) = self.binary(r)
                && self.text(bl) == self.text(l)
                && matches!(bop, "+" | "-" | "*" | "/")
            {
                return vec![self.seg(n, Kind::Change, self.compound(l, bop, br), vec![])];
            }
            let top_level_python = self.lang == Lang::Python && n.parent().is_some_and(|q| q.kind() == "module");
            if top_level_python && matches!(l.kind(), "identifier" | "pattern_list") {
                let shouting = !self.text(l).chars().any(|c| c.is_lowercase());
                let key = if shouting { "remember_fixed" } else { "remember_as" };
                return vec![self.seg(
                    n,
                    Kind::Memory,
                    p(key).with("a", self.expr(l)).with("b", self.value(r)),
                    vec![],
                )];
            }
            // `self.speed = speed` stores what was handed in.
            if l.kind() != "identifier" && last_part(self.text(l)) == self.text(r) {
                return vec![self.seg(n, Kind::Memory, p("keep_given").with("a", self.expr(r)), vec![])];
            }
            let (children, b) = self.value_with_steps(r);
            return vec![self.seg(n, Kind::Change, p("set").with("a", self.expr(l)).with("b", b), children)];
        }
        if self.lang == Lang::CSharp && matches!(op, "+=" | "-=") && self.is_reaction(r) {
            let (what, run) = (name(last_part(self.text(l))), self.arg(r));
            let steps =
                self.function_body(r).filter(|_| is_function(r)).map(|b| self.body(Some(b))).unwrap_or_default();
            let phrase = match (op, steps.is_empty()) {
                ("-=", _) => p("when_stop").with("x", what).with("f", run),
                (_, false) => p("when").with("x", what),
                _ => p("when_run").with("x", what).with("f", run),
            };
            return vec![self.seg(n, Kind::Event, phrase, steps)];
        }
        vec![self.seg(n, Kind::Change, self.compound(l, op.trim_end_matches('='), r), vec![])]
    }

    /// Whether this is a recipe to run later rather than a number to add.
    fn is_reaction(&self, r: Node<'a>) -> bool {
        let title = last_part(self.text(r));
        is_function(r)
            || r.kind() == "identifier"
                && ["void", "Task"].iter().any(|kind| self.src.contains(&format!("{kind} {title}(")))
    }

    fn compound(&self, l: Node<'a>, op: &str, r: Node<'a>) -> Phrase {
        let texty = matches!(
            r.kind(),
            "string" | "string_literal" | "template_string" | "interpolated_string_expression" | "list" | "array"
        );
        let key = match op {
            "+" if texty => "add_end",
            "+" => "raise",
            "-" => "lower",
            "*" => "multiply",
            "/" => "divide",
            "??" | "||" => "set_if_empty",
            "" => "set",
            _ => return p("unknown").with("x", Arg::Code(format!("{} {op}= {}", self.text(l), self.text(r)))),
        };
        p(key).with("a", self.expr(l)).with("b", self.expr(r))
    }

    /// A value that may be an inline function or a block-like expression.
    fn value_with_steps(&self, r: Node<'a>) -> (Vec<Segment>, Arg) {
        if matches!(r.kind(), "match_expression" | "switch_expression" | "if_expression" | "block")
            && self.simple_if(r).is_none()
        {
            return (self.stmt(r), p("steps_below").into());
        }
        if r.kind() == "object" {
            let steps = named(r).into_iter().flat_map(|m| match m.kind() {
                "method_definition" => self.function(m),
                "pair" => match (self.field(m, &["key"]), self.field(m, &["value"])) {
                    (Some(k), Some(v)) if is_function(v) => self.named_function(m, self.text(k), v),
                    _ => vec![],
                },
                _ => vec![],
            });
            return (steps.collect(), self.value(r));
        }
        if let Some(call) = self.call(r)
            && let Some(f) = call.args.iter().copied().find(|a| is_function(*a) && self.function_body(*a).is_some())
        {
            return (self.body(self.function_body(f)), self.expr(r));
        }
        (vec![], self.value(r))
    }

    fn value(&self, r: Node<'a>) -> Arg {
        if r.kind() == "expression_list" { self.list(&named(r)) } else { self.expr(r) }
    }

    fn memory(&self, n: Node<'a>) -> Vec<Segment> {
        let mut out = self.memory_inner(n);
        let Some(last) = out.last_mut() else { return out };
        // What happens when it is read or changed: C# and GDScript keep that beside the value.
        if let Some(all) = self.field(n, &["accessors", "setget"]) {
            for a in named(all) {
                let Some(body) = self.field(a, &["body"]) else { continue };
                let reads = a.kind() == "get_body"
                    || self
                        .text(a)
                        .split(['{', '='])
                        .next()
                        .is_some_and(|t| t.split_whitespace().last() == Some("get"));
                let steps = match body.kind() {
                    "arrow_expression_clause" => named(body).into_iter().flat_map(|e| self.expr_or_give(e)).collect(),
                    _ => self.body(Some(body)),
                };
                last.children.push(self.seg(a, Kind::Event, p(if reads { "on_read" } else { "on_change" }), steps));
            }
        }
        // Rust: `let Some(x) = y else { return };`
        if self.lang == Lang::Rust
            && let Some(alt) = self.field(n, &["alternative"])
        {
            last.children.push(self.seg(alt, Kind::Decision, p("no_fit"), self.body(Some(alt))));
        }
        out
    }

    fn memory_inner(&self, n: Node<'a>) -> Vec<Segment> {
        let decls: Vec<Node> =
            named(n).into_iter().filter(|c| matches!(c.kind(), "variable_declarator" | "init_declarator")).collect();
        // C# wraps the declarators once more; Lua wraps an assignment.
        if decls.is_empty()
            && let Some(inner) = self.child(n, &["variable_declaration", "assignment_statement"])
        {
            if inner.kind() == "assignment_statement" {
                let parts = named(inner);
                if let [l, r] = parts[..] {
                    let values = named(r);
                    if let [f] = values[..]
                        && is_function(f)
                    {
                        return self.named_function(n, self.text(l), f);
                    }
                    let phrase = p("remember_as").with("a", self.expr(l)).with("b", self.list(&values));
                    return vec![self.seg(n, Kind::Memory, phrase, vec![])];
                }
            }
            let tunable = self.text(n).contains("[SerializeField") || self.text(n).contains("[Export");
            let mut out = self.declarators(n, inner, tunable);
            if self.text(n).contains("const ") {
                out.iter_mut().filter(|s| s.phrase.key == "remember_as").for_each(|s| s.phrase.key = "remember_fixed");
            }
            return out;
        }
        if !decls.is_empty() {
            return self.declarators(n, n, false);
        }
        // Lua's `local x` keeps its names in a list.
        if self.lang == Lang::Lua {
            return vec![self.seg(n, Kind::Memory, p("remember").with("a", self.list(&named(n))), vec![])];
        }
        let Some(title) = self.field(n, &["name", "pattern", "property", "declarator"]) else {
            return vec![self.unknown(n)];
        };
        // C++: `void hit(int x);` announces a function, `struct X {...};` a blueprint.
        if self.lang == Lang::Cpp {
            if let Some(t) = self.field(n, &["type"])
                && t.child_by_field_name("body").is_some()
            {
                return self.stmt(t);
            }
            if self.has_function_declarator(title) {
                return self.function(n);
            }
        }
        let kind_words = self.type_words(n);
        let a = name(self.declared_name(title));
        let mut value = self.field(n, &["value", "default_value"]);
        if n.kind() == "property_declaration" && value.is_some_and(|v| v.kind() == "arrow_expression_clause") {
            value = value.and_then(|v| named(v).into_iter().next());
            if let Some(v) = value {
                return vec![self.seg(n, Kind::Memory, p("worked_out").with("a", a).with("b", self.expr(v)), vec![])];
            }
        }
        let fixed = matches!(n.kind(), "const_statement" | "const_item" | "static_item" | "preproc_def");
        let tunable = self.child(n, &["annotations"]).is_some_and(|c| self.text(c).contains("@export"));
        let Some(v) = value else {
            let phrase = match kind_words {
                Some(k) => p("remember_kind").with("a", a).with("kind", k),
                None => p("remember").with("a", a),
            };
            return vec![self.seg(n, Kind::Memory, phrase, vec![])];
        };
        if is_function(v) {
            return self.named_function(n, self.text(title), v);
        }
        let key = match (fixed, tunable) {
            (true, _) => "remember_fixed",
            (_, true) => "remember_tunable",
            _ => "remember_as",
        };
        let (children, b) = if v.kind() == "preproc_arg" {
            (vec![], Arg::Value(self.text(v).trim().to_string()))
        } else {
            self.value_with_steps(v)
        };
        vec![self.seg(n, Kind::Memory, p(key).with("a", a).with("b", b), children)]
    }

    fn declarators(&self, whole: Node<'a>, holder: Node<'a>, tunable: bool) -> Vec<Segment> {
        let decls: Vec<Node> = named(holder)
            .into_iter()
            .filter(|c| matches!(c.kind(), "variable_declarator" | "init_declarator"))
            .collect();
        let single = decls.len() == 1;
        let mut out = vec![];
        for d in decls {
            let at = if single { whole } else { d };
            let Some(title) = self.field(d, &["name", "declarator"]).or_else(|| named(d).into_iter().next()) else {
                out.push(self.unknown(at));
                continue;
            };
            let a = if matches!(title.kind(), "object_pattern" | "array_pattern") {
                self.list(&named(title))
            } else {
                name(self.declared_name(title))
            };
            // C# has no field for the value, so take what follows the name.
            let value = self.field(d, &["value"]).or_else(|| {
                (self.lang == Lang::CSharp).then(|| named(d).into_iter().rfind(|c| c.id() != title.id())).flatten()
            });
            let Some(v) = value else {
                let phrase = match self.type_words(holder) {
                    Some(k) => p("remember_kind").with("a", a).with("kind", k),
                    None => p("remember").with("a", a),
                };
                out.push(self.seg(at, Kind::Memory, phrase, vec![]));
                continue;
            };
            if is_function(v) {
                out.extend(self.named_function(at, self.text(title), v));
                continue;
            }
            if let Some(call) = self.call(v)
                && call.name == "require"
                && let Some(from) = call.args.first()
            {
                let phrase = p("import_from").with("x", a).with("from", self.expr(*from));
                out.push(self.seg(at, Kind::Setup, phrase, vec![]));
                continue;
            }
            let shouting = {
                let t = self.text(title);
                t.len() > 1 && !t.chars().any(|c| c.is_lowercase()) && self.text(whole).starts_with("const")
            };
            let key = match (tunable, shouting) {
                (true, _) => "remember_tunable",
                (_, true) => "remember_fixed",
                _ => "remember_as",
            };
            // C++: `Ball b(2);`
            if v.kind() == "argument_list" {
                let kind = self.field(holder, &["type"]).map_or("", |t| strip_generic(self.text(t)));
                let b = p("new_with").with("x", name(last_part(kind))).with("args", self.list(&named(v)));
                out.push(self.seg(at, Kind::Memory, p("remember_as").with("a", a).with("b", b), vec![]));
                continue;
            }
            let (children, b) = self.value_with_steps(v);
            out.push(self.seg(at, Kind::Memory, p(key).with("a", a).with("b", b), children));
        }
        out
    }

    /// The bare name inside a C++ declarator such as `*const name[4]`.
    fn declared_name(&self, n: Node<'a>) -> &'a str {
        let mut at = n;
        for _ in 0..8 {
            if matches!(at.kind(), "identifier" | "field_identifier" | "property_identifier" | "qualified_identifier") {
                break;
            }
            match self
                .field(at, &["declarator"])
                .or_else(|| (at.kind() == "reference_declarator").then(|| named(at).into_iter().next()).flatten())
            {
                Some(d) => at = d,
                None => break,
            }
        }
        self.text(at)
    }

    fn has_function_declarator(&self, n: Node<'a>) -> bool {
        let mut at = Some(n);
        while let Some(a) = at {
            if a.kind() == "function_declarator" {
                return true;
            }
            at = self.field(a, &["declarator"]);
        }
        false
    }

    fn type_words(&self, n: Node<'a>) -> Option<Arg> {
        let t = self.text(self.field(n, &["type"])?);
        let t = t.trim_start_matches(':').trim();
        let bare = t.trim_start_matches('&').trim_end_matches(['*', '&', '?']).trim();
        let key = match bare {
            "" | "var" | "auto" | "any" | "let" | "dynamic" | "Variant" => return None,
            "int" | "float" | "double" | "number" | "uint" | "long" | "short" | "decimal" | "i8" | "i16" | "i32"
            | "i64" | "u8" | "u16" | "u32" | "u64" | "usize" | "isize" | "f32" | "f64" | "size_t" | "uint32_t"
            | "int32_t" | "int32" | "uint32" | "uint8" => "t_number",
            "string" | "String" | "str" | "std::string" | "char" | "FString" | "FName" => "t_text",
            "bool" | "boolean" => "t_bool",
            _ if bare.ends_with("[]")
                || bare.starts_with("Vec<")
                || bare.contains("List<")
                || bare.contains("vector<") =>
            {
                "t_list"
            }
            _ => return Some(name(strip_generic(bare))),
        };
        Some(p(key).into())
    }

    fn class(&self, n: Node<'a>) -> Vec<Segment> {
        let title = self.field(n, &["name", "type"]).map_or("", |c| strip_generic(self.text(c)));
        let children: Vec<Segment> = self.field(n, &["body"]).map(|b| self.block(b)).unwrap_or_default();
        let base = self
            .field(n, &["superclasses", "trait", "extends"])
            .or_else(|| self.child(n, &["class_heritage", "base_list", "base_class_clause", "extends_clause"]));
        let base = base.and_then(|b| {
            let text = self.text(b).trim();
            let text = text.strip_prefix("extends ").unwrap_or(text);
            let text = text.trim_matches(|c| c == '(' || c == ')' || c == ':' || c == ' ');
            let first = text.split([',', ' ']).find(|w| {
                !w.is_empty() && !matches!(*w, "public" | "private" | "protected" | "virtual") && !w.contains('=')
            })?;
            let first = strip_generic(first);
            let first = first.rsplit(['.', ':']).next().unwrap_or(first);
            (!first.is_empty() && first != "object").then(|| self.kind_name(first))
        });
        let me = name(title);
        let phrase = match (n.kind(), base) {
            ("impl_item", Some(b)) => p("impl_for").with("x", me).with("base", b),
            ("impl_item", None) => p("impl").with("x", me),
            ("interface_declaration" | "trait_item", _) => p("promise").with("x", me),
            (_, Some(b)) => p("class_from").with("x", me).with("base", b),
            (_, None) => p("class").with("x", me),
        };
        let mut s = self.seg(n, Kind::Blueprint, phrase, children);
        s.name = Some(title.to_string());
        vec![s]
    }

    /// Engine classes that have a plain description.
    fn kind_name(&self, raw: &str) -> Arg {
        known::base(raw).map_or_else(|| name(raw), |k| p(k).into())
    }

    fn function_body<'t>(&self, f: Node<'t>) -> Option<Node<'t>> {
        let b = self.field(f, &["body"]).or_else(|| named(f).into_iter().find(|c| is_block(*c)))?;
        is_block(b).then_some(b)
    }

    fn function(&self, n: Node<'a>) -> Vec<Segment> {
        let mut params = self.field(n, &["parameters"]);
        let title = if self.lang == Lang::Cpp {
            let mut d = self.field(n, &["declarator"]);
            while let Some(x) = d {
                if x.kind() == "function_declarator" {
                    params = self.field(x, &["parameters"]);
                    d = self.field(x, &["declarator"]);
                    break;
                }
                d = self.field(x, &["declarator"]).or_else(|| named(x).into_iter().last());
            }
            d
        } else {
            self.field(n, &["name"])
        };
        let title = match n.kind() {
            "constructor_definition" => "_init",
            _ => title.map_or("", |c| self.text(c)),
        };
        self.function_with(n, title, params, n)
    }

    /// `const jump = () => {...}` and friends.
    fn named_function(&self, whole: Node<'a>, title: &'a str, f: Node<'a>) -> Vec<Segment> {
        let params = self.field(f, &["parameters", "parameter"]);
        self.function_with(whole, title, params, f)
    }

    fn function_with(&self, whole: Node<'a>, title: &str, params: Option<Node<'a>>, f: Node<'a>) -> Vec<Segment> {
        let body = self.field(f, &["body"]).or_else(|| named(f).into_iter().find(|c| is_block(*c)));
        let mut children = self.body(body);
        if let Some(b) = body
            && b.kind() == "arrow_expression_clause"
        {
            children = named(b).into_iter().flat_map(|c| self.expr_or_give(c)).collect();
        }
        // C++: `Ball(int x) : x_(x)` stores values before the body runs.
        if let Some(l) = self.child(f, &["field_initializer_list"]) {
            let stored = named(l).into_iter().filter_map(|i| {
                let parts = named(i);
                let [a, b] = parts[..] else { return None };
                let values = named(b);
                if let [v] = values[..]
                    && self.text(a).trim_matches('_') == self.text(v)
                {
                    return Some(self.seg(i, Kind::Memory, p("keep_given").with("a", self.expr(v)), vec![]));
                }
                let phrase = p("set").with("a", self.expr(a)).with("b", self.list(&values));
                Some(self.seg(i, Kind::Change, phrase, vec![]))
            });
            children.splice(0..0, stored.collect::<Vec<_>>());
        }
        let mut given: Vec<Arg> = vec![];
        let list = match params {
            Some(q) if named(q).is_empty() && q.kind().contains("identifier") => vec![q],
            Some(q) => named(q),
            None => vec![],
        };
        for q in list {
            let label = self.param_name(q);
            if !label.is_empty() && !matches!(label, "self" | "this" | "cls" | "&self" | "&mut self") {
                given.push(name(label));
            }
        }
        let class = self.enclosing_class(whole);
        let event = known::event(self, title, class.as_deref());
        let (kind, head) = match event {
            Some(ev) => {
                if ev.key == "ev_frame" || ev.key == "ev_physics" {
                    given.clear();
                }
                (Kind::Event, ev)
            }
            None => (Kind::Recipe, p("recipe").with("x", name(last_part(title)))),
        };
        let phrase =
            if given.is_empty() { head } else { p("using_params").with("head", head).with("params", capped(given)) };
        let mut s = self.seg(whole, kind, phrase, children);
        s.name = Some(title.to_string());
        vec![s]
    }

    fn expr_or_give(&self, c: Node<'a>) -> Vec<Segment> {
        if self.call(c).is_some() || c.kind().contains("assignment") {
            self.expr_stmt(c, c)
        } else {
            vec![self.seg(c, Kind::Finish, p("give").with("x", self.expr(c)), vec![])]
        }
    }

    fn param_name(&self, q: Node<'a>) -> &'a str {
        if is_comment(q) || matches!(q.kind(), "attribute_item" | "self_parameter") {
            return "";
        }
        let inner = self.field(q, &["name", "pattern", "left", "declarator"]);
        match inner {
            Some(i) => self.declared_name(i),
            None if q.kind() == "parameter_declaration" => "",
            None => named(q).first().map_or_else(|| self.text(q), |c| self.text(*c)),
        }
    }

    fn enclosing_class(&self, n: Node<'a>) -> Option<String> {
        let mut at = n.parent();
        while let Some(q) = at {
            if q.kind().starts_with("class") || q.kind().starts_with("struct") {
                return self.field(q, &["name"]).map(|c| self.text(c).to_string());
            }
            at = q.parent();
        }
        None
    }

    fn is_main_guard(&self, n: Node<'a>) -> bool {
        self.lang == Lang::Python
            && self.field(n, &["condition"]).is_some_and(|c| {
                let t = self.text(c);
                t.contains("__name__") && t.contains("__main__")
            })
    }

    fn if_chain(&self, first: Node<'a>) -> Vec<Segment> {
        let mut out = vec![];
        let mut at = Some(first);
        let mut key = "if";
        while let Some(n) = at.take() {
            let Some(c) = self.field(n, &["condition"]) else {
                out.push(self.unknown(n));
                break;
            };
            let then = self.field(n, &["consequence", "body"]);
            let mut s = self.seg(n, Kind::Decision, p(key).with("cond", self.cond(c)), self.body(then));
            // This branch ends where the next one begins.
            if let Some(t) = then {
                self.end_at(&mut s, t);
            }
            out.push(s);
            key = "elif";
            for alt in self.fields(n, "alternative") {
                match alt.kind() {
                    "elif_clause" | "elseif_statement" => {
                        let cond = self.field(alt, &["condition"]).map(|c| self.cond(c));
                        let body = self.body(self.field(alt, &["consequence", "body"]));
                        match cond {
                            Some(cond) => out.push(self.seg(alt, Kind::Decision, p("elif").with("cond", cond), body)),
                            None => out.push(self.unknown(alt)),
                        }
                    }
                    "else_clause" | "else_statement" => {
                        let inner =
                            self.field(alt, &["body"]).or_else(|| named(alt).into_iter().find(|c| !is_comment(*c)));
                        match inner {
                            Some(i) if matches!(i.kind(), "if_statement" | "if_expression") => at = Some(i),
                            inner => out.push(self.seg(alt, Kind::Decision, p("else"), self.body(inner))),
                        }
                    }
                    "if_statement" | "if_expression" => at = Some(alt),
                    _ => out.push(self.seg(alt, Kind::Decision, p("else"), self.body(Some(alt)))),
                }
            }
        }
        out
    }

    fn end_at(&self, s: &mut Segment, last: Node) {
        let end = (last.start_byte() + self.text(last).trim_end().len()).max(s.bytes.start);
        s.bytes.end = end;
        s.end = s.start + self.src[s.bytes.clone()].matches('\n').count();
    }

    fn switch(&self, n: Node<'a>) -> Vec<Segment> {
        let subject = self.field(n, &["value", "condition", "subject"]).or_else(|| named(n).into_iter().next());
        let body = self.field(n, &["body"]).unwrap_or(n);
        let mut cases = vec![];
        for c in named(body) {
            if is_comment(c) {
                self.comment(c, &mut cases);
                continue;
            }
            let is_body = |x: &Node| {
                is_block(*x)
                    || x.kind().ends_with("_statement")
                    || matches!(x.kind(), "declaration" | "lexical_declaration")
            };
            let (labels, steps): (Vec<Node>, Vec<Node>) = match c.kind() {
                "switch_case" | "switch_default" | "case_statement" | "switch_section" | "case_clause"
                | "pattern_section" => named(c).into_iter().filter(|x| !is_comment(*x)).partition(|x| !is_body(x)),
                "match_arm" | "switch_expression_arm" => {
                    let v = self.field(c, &["value"]).or_else(|| named(c).into_iter().last());
                    (
                        self.field(c, &["pattern"]).or_else(|| named(c).into_iter().next()).into_iter().collect(),
                        v.into_iter().collect(),
                    )
                }
                _ => continue,
            };
            let mut children: Vec<Segment> = steps
                .iter()
                .filter(|s| s.kind() != "break_statement")
                .flat_map(|s| {
                    if is_block(*s) {
                        self.block(*s)
                    } else if c.kind() == "match_arm" || c.kind() == "switch_expression_arm" {
                        if matches!(s.kind(), "match_expression" | "if_expression") {
                            self.stmt(*s)
                        } else {
                            self.expr_or_give(*s)
                        }
                    } else {
                        self.stmt(*s)
                    }
                })
                .collect();
            // The `break` that closes a case is grammar, not something the game does.
            if children.last().is_some_and(|s| s.phrase.key == "break")
                && c.kind() != "pattern_section"
                && c.kind() != "match_arm"
            {
                children.pop();
            }
            // Without a `break`, the steps of the next case follow.
            if matches!(c.kind(), "switch_case" | "switch_default" | "case_statement")
                && c.next_named_sibling().is_some()
                && !steps.last().is_some_and(|s| self.leaves(*s))
            {
                children.push(self.seg(c, Kind::Do, p("falls_on"), vec![]));
            }
            let values: Vec<Arg> = labels.iter().map(|l| self.pattern(*l)).collect();
            let default = values.is_empty() || labels.iter().any(|l| self.text(*l) == "_");
            let phrase = if default { p("default") } else { p("case").with("x", capped(values)) };
            cases.push(self.seg(c, Kind::Decision, phrase, children));
        }
        let phrase = match subject {
            Some(s) if s.id() != body.id() => p("switch").with("x", self.expr(s)),
            _ => return vec![self.unknown(n)],
        };
        vec![self.seg(n, Kind::Decision, phrase, cases)]
    }

    /// Whether nothing after this step runs.
    fn leaves(&self, n: Node<'a>) -> bool {
        match n.kind() {
            "break_statement" | "return_statement" | "throw_statement" | "continue_statement" | "goto_statement" => {
                true
            }
            "if_statement" => {
                let other = self.field(n, &["alternative"]).and_then(|a| named(a).into_iter().last());
                self.field(n, &["consequence"]).is_some_and(|c| self.leaves(c)) && other.is_some_and(|o| self.leaves(o))
            }
            _ if is_block(n) => named(n).into_iter().rfind(|c| !is_comment(*c)).is_some_and(|c| self.leaves(c)),
            _ => false,
        }
    }

    fn pattern(&self, n: Node<'a>) -> Arg {
        match n.kind() {
            "match_pattern" | "constant_pattern" | "case_pattern" | "as_pattern" | "parenthesized_pattern" => {
                let inner = named(n).first().map_or_else(|| self.code(n), |c| self.pattern(*c));
                match n.child_by_field_name("condition") {
                    Some(c) => p("pattern_if").with("x", inner).with("cond", self.cond(c)).into(),
                    None => inner,
                }
            }
            "tuple_struct_pattern" => {
                let all = named(n);
                match all.split_first() {
                    Some((head, rest)) if !rest.is_empty() => {
                        p("pattern_with").with("x", self.expr(*head)).with("args", self.list(rest)).into()
                    }
                    _ => self.code(n),
                }
            }
            _ => self.expr(n),
        }
    }

    fn try_block(&self, n: Node<'a>) -> Vec<Segment> {
        let body = self.field(n, &["body"]).or_else(|| named(n).into_iter().find(|c| is_block(*c)));
        let mut s = self.seg(n, Kind::Safety, p("try"), self.body(body));
        if let Some(b) = body {
            self.end_at(&mut s, b);
        }
        let mut out = vec![s];
        for c in named(n) {
            let block = self.field(c, &["body"]).or_else(|| named(c).into_iter().find(|x| is_block(*x)));
            match c.kind() {
                "catch_clause" | "except_clause" | "except_group_clause" => {
                    out.push(self.seg(c, Kind::Safety, p("catch"), self.body(block)))
                }
                "finally_clause" => out.push(self.seg(c, Kind::Safety, p("finally"), self.body(block))),
                "else_clause" => out.push(self.seg(c, Kind::Safety, p("try_else"), self.body(block))),
                _ => {}
            }
        }
        out
    }

    fn for_loop(&self, n: Node<'a>) -> Vec<Segment> {
        let body = self.body(self.field(n, &["body"]));
        let phrase = self.for_phrase(n);
        self.with_else(n, vec![self.seg(n, Kind::Repeat, phrase, body)])
    }

    /// Python's loops can have an `else`, which runs when nothing stopped them early.
    fn with_else(&self, n: Node<'a>, mut out: Vec<Segment>) -> Vec<Segment> {
        let Some(alt) = self.field(n, &["alternative"]) else { return out };
        if let (Some(s), Some(b)) = (out.first_mut(), self.field(n, &["body"])) {
            self.end_at(s, b);
        }
        let steps = self.body(self.field(alt, &["body"]));
        out.push(self.seg(alt, Kind::Decision, p("loop_else"), steps));
        out
    }

    fn for_phrase(&self, n: Node<'a>) -> Phrase {
        let clause = self.field(n, &["clause"]).unwrap_or(n);
        if clause.kind() == "for_numeric_clause"
            && let (Some(i), Some(a), Some(b)) =
                (self.field(clause, &["name"]), self.field(clause, &["start"]), self.field(clause, &["end"]))
        {
            let step = self.field(clause, &["step"]);
            if self.text(a) == "1" && step.is_none() {
                return p("times").with("n", self.expr(b)).with("i", self.expr(i));
            }
            let phrase = p(if step.is_some() { "count_step" } else { "count_to" })
                .with("i", self.expr(i))
                .with("a", self.expr(a))
                .with("b", self.expr(b));
            return match step {
                Some(s) => phrase.with("step", self.expr(s)),
                None => phrase,
            };
        }
        if clause.kind() == "for_generic_clause" {
            let parts = named(clause);
            if let [vars, lists] = parts[..] {
                return self.for_each(self.loop_vars(vars), named(lists).first().copied().unwrap_or(lists));
            }
        }
        // C-style: for (let i = 0; i < 10; i++)
        let init = self.field(n, &["initializer"]);
        let cond = self.field(n, &["condition"]);
        let step = self.field(n, &["increment", "update"]);
        if n.kind() == "for_statement" && self.field(n, &["left"]).is_none() {
            if let (Some(i), Some(c), Some(s)) = (init, cond, step)
                && let Some(phrase) = self.counting(i, c, s)
            {
                return phrase;
            }
            return match (cond.filter(|c| c.is_named()), step.and_then(|s| self.expr_stmt(s, s).into_iter().next())) {
                (Some(c), Some(s)) => {
                    p("while_step").with("cond", self.cond(c)).with("step", Arg::Inline(Box::new(s.phrase)))
                }
                (Some(c), None) => p("while").with("cond", self.cond(c)),
                _ => p("forever"),
            };
        }
        let var = self.field(n, &["left", "pattern", "declarator"]);
        let list = self.field(n, &["right", "value"]);
        match (var, list) {
            (Some(v), Some(l)) => {
                if n.kind() == "for_in_statement" && self.field(n, &["operator"]).is_some_and(|o| self.text(o) == "in")
                {
                    return p("for_each_key").with("item", self.expr(v)).with("list", self.expr(l));
                }
                if self.lang == Lang::Cpp {
                    return p("for_each").with("item", name(self.declared_name(v))).with("list", self.expr(l));
                }
                self.for_each(self.loop_vars(v), l)
            }
            _ => p("unknown").with("x", self.code(n)),
        }
    }

    fn loop_vars(&self, v: Node<'a>) -> Arg {
        let inner = named(v);
        if inner.is_empty() { self.expr(v) } else { self.list(&inner) }
    }

    fn for_each(&self, item: Arg, list: Node<'a>) -> Phrase {
        if list.kind() == "range_expression" {
            let ends = named(list);
            if let [a, b] = ends[..] {
                let key = if self.text(list).contains("..=") { "count_to" } else { "count_until" };
                if key == "count_until" && self.text(a) == "0" {
                    return p("times").with("n", self.expr(b)).with("i", item);
                }
                return p(key).with("i", item).with("a", self.expr(a)).with("b", self.expr(b));
            }
        }
        if let Some(call) = self.call(list) {
            if call.name == "range" && call.obj.is_none() {
                match call.args[..] {
                    [n] => return p("times").with("n", self.expr(n)).with("i", item),
                    [a, b] => {
                        return p("count_until").with("i", item).with("a", self.expr(a)).with("b", self.expr(b));
                    }
                    [a, b, s] => {
                        return p("count_until_step")
                            .with("i", item)
                            .with("a", self.expr(a))
                            .with("b", self.expr(b))
                            .with("step", self.expr(s));
                    }
                    _ => {}
                }
            }
            // `ipairs(enemies)` and `enemies.iter()` are just the enemies.
            if call.obj.is_none()
                && matches!(call.name.as_str(), "enumerate" | "ipairs" | "pairs" | "list" | "iter")
                && call.args.len() == 1
            {
                return p("for_each").with("item", item).with("list", self.expr(call.args[0]));
            }
            if matches!(
                call.name.as_str(),
                "iter" | "iter_mut" | "into_iter" | "items" | "values" | "entries" | "enumerate" | "duplicate"
            ) && call.args.is_empty()
                && let Some(o) = call.obj
            {
                return p("for_each").with("item", item).with("list", o);
            }
        }
        // GDScript: `for i in 10`.
        if list.kind() == "integer" {
            return p("times").with("n", self.expr(list)).with("i", item);
        }
        p("for_each").with("item", item).with("list", self.expr(list))
    }

    fn counting(&self, init: Node<'a>, cond: Node<'a>, step: Node<'a>) -> Option<Phrase> {
        let decl = if init.kind() == "variable_declaration"
            || init.kind() == "lexical_declaration"
            || init.kind() == "declaration"
        {
            let d = self.child(init, &["variable_declarator", "init_declarator"])?;
            let title = self.field(d, &["name", "declarator"])?;
            let value = self.field(d, &["value"]).or_else(|| named(d).into_iter().rfind(|c| c.id() != title.id()))?;
            (title, value)
        } else {
            (self.field(init, &["left"])?, self.field(init, &["right"])?)
        };
        let cond = if cond.kind() == "expression_statement" { named(cond).into_iter().next()? } else { cond };
        let (l, op, r) = self.binary(cond)?;
        let t = self.text(step);
        let i = self.text(decl.0);
        if self.text(l) != i || !t.contains(i) || t.contains(',') {
            return None;
        }
        let up = t.contains("++") || t.replace(' ', "") == format!("{i}+=1");
        let down = t.contains("--") || t.replace(' ', "") == format!("{i}-=1");
        let key = match op {
            "<" if up && self.text(decl.1) == "0" => {
                return Some(p("times").with("n", self.expr(r)).with("i", self.expr(decl.0)));
            }
            "<" if up => "count_until",
            "<=" if up => "count_to",
            ">=" if down => "count_down",
            _ => return None,
        };
        Some(p(key).with("i", self.expr(decl.0)).with("a", self.expr(decl.1)).with("b", self.expr(r)))
    }

    fn import(&self, n: Node<'a>) -> Phrase {
        let from = self.field(n, &["source", "module_name"]);
        let what: Vec<Arg> = match n.kind() {
            "import_statement" if self.lang != Lang::Python => {
                let mut names = vec![];
                if let Some(c) = self.child(n, &["import_clause"]) {
                    self.collect_names(c, &mut names);
                }
                names
            }
            "import_statement" | "import_from_statement" | "future_import_statement" => {
                let list = self.fields(n, "name");
                if list.is_empty() {
                    return p("import_all").with("from", from.map_or_else(|| self.code(n), |f| name(self.text(f))));
                }
                list.into_iter().map(|c| name(self.text(self.field(c, &["alias"]).unwrap_or(c)))).collect()
            }
            _ => {
                let t = self.text(n).trim_end_matches(';');
                let t = ["using static ", "using ", "pub use ", "use ", "#include ", "extern crate "]
                    .iter()
                    .find_map(|q| t.strip_prefix(q))
                    .unwrap_or(t)
                    .trim();
                let t = t.trim_matches(|c| c == '"' || c == '<' || c == '>');
                return p("import").with("x", Arg::Value(shorten(t)));
            }
        };
        match (what.is_empty(), from) {
            (false, Some(f)) => {
                let f = if f.kind() == "string" { self.expr(f) } else { name(self.text(f)) };
                p("import_from").with("x", capped(what)).with("from", f)
            }
            (false, None) => p("import").with("x", capped(what)),
            (true, Some(f)) => p("import").with("x", self.expr(f)),
            (true, None) => p("import").with("x", self.code(n)),
        }
    }

    fn collect_names(&self, n: Node<'a>, out: &mut Vec<Arg>) {
        if n.kind() == "import_specifier" {
            let label = self.field(n, &["alias", "name"]).unwrap_or(n);
            out.push(name(self.text(label)));
        } else if n.kind() == "identifier" {
            out.push(name(self.text(n)));
        } else {
            named(n).into_iter().for_each(|c| self.collect_names(c, out));
        }
    }

    fn names_in(&self, n: Node<'a>) -> Arg {
        let mut names = vec![];
        let mut left: Vec<Node> = named(n).into_iter().filter(|c| c.kind() != "object").rev().collect();
        while let Some(c) = left.pop() {
            if c.kind().ends_with("identifier") {
                names.push(name(self.text(c)));
            } else {
                left.extend(named(c).into_iter().rev());
            }
        }
        if names.is_empty() { self.code(n) } else { capped(names) }
    }

    // ---------------------------------------------------------------- expressions

    pub fn list(&self, items: &[Node<'a>]) -> Arg {
        capped(items.iter().filter(|c| !is_comment(**c)).map(|c| self.expr(*c)).collect())
    }

    /// A call argument.
    pub fn arg(&self, n: Node<'a>) -> Arg {
        if is_function(n) && self.function_body(n).is_some() {
            return p("steps_below").into();
        }
        self.expr(n)
    }

    /// Splits `a + b` into its parts, looking through parentheses and wrappers.
    pub fn binary(&self, n: Node<'a>) -> Option<(Node<'a>, &'a str, Node<'a>)> {
        match n.kind() {
            "condition_clause" | "expression_list" if named(n).len() == 1 => self.binary(named(n)[0]),
            "binary_expression" | "binary_operator" | "boolean_operator" => {
                Some((self.field(n, &["left"])?, self.operator(n), self.field(n, &["right"])?))
            }
            "comparison_operator" => {
                let sides = named(n);
                match sides[..] {
                    [a, b] => {
                        // `not in` and `is not` are two words, so take all the text between.
                        let op = self.src[a.end_byte()..b.start_byte()].trim();
                        Some((a, op, b))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// An expression read as something that is true or false.
    pub fn cond(&self, n: Node<'a>) -> Arg {
        self.once(n, true)
    }

    /// Works a value or a condition out, unless that was done before.
    fn once(&self, n: Node<'a>, cond: bool) -> Arg {
        if self.depth.get() > MAX_DEPTH {
            return self.code(n);
        }
        let logic = matches!(
            n.kind(),
            "binary_expression"
                | "binary_operator"
                | "boolean_operator"
                | "unary_expression"
                | "unary_operator"
                | "not_operator"
                | "prefix_unary_expression"
                | "parenthesized_expression"
        );
        if logic && let Some(x) = self.known.borrow().get(&(n.id(), cond)) {
            return x.clone();
        }
        self.depth.set(self.depth.get() + 1);
        let out = if cond { self.cond_inner(n) } else { self.expr_inner(n) };
        self.depth.set(self.depth.get() - 1);
        if logic {
            self.known.borrow_mut().insert((n.id(), cond), out.clone());
        }
        out
    }

    fn cond_inner(&self, n: Node<'a>) -> Arg {
        match n.kind() {
            "condition_clause" | "parenthesized_expression" if named(n).len() == 1 => {
                return self.cond(named(n)[0]);
            }
            "binary_expression" | "binary_operator" | "boolean_operator" => {
                if let Some((l, op, r)) = self.binary(n) {
                    let key = match op {
                        "&&" | "and" => "and",
                        "||" | "or" => "or",
                        _ => return self.expr(n),
                    };
                    let side = |s: Node<'a>| {
                        let x = self.cond(s);
                        // Brackets matter only where "and" meets "or".
                        match x.key() {
                            Some(k @ ("and" | "or")) if k != key => p("group").with("x", x).into(),
                            _ => x,
                        }
                    };
                    return p(key).with("a", side(l)).with("b", side(r)).into();
                }
            }
            "unary_expression" | "unary_operator" | "not_operator" | "prefix_unary_expression" => {
                if matches!(self.operator(n), "!" | "not")
                    && let Some(x) = self.field(n, &["argument", "operand"]).or_else(|| named(n).into_iter().last())
                {
                    let inner =
                        if x.kind() == "parenthesized_expression" { named(x).first().copied().unwrap_or(x) } else { x };
                    if let Some((l, op, r)) = self.binary(inner)
                        && matches!(op, "in" | "==" | "===")
                    {
                        let key = if op == "in" { "not_in" } else { "not_equal" };
                        return p(key).with("a", self.expr(l)).with("b", self.expr(r)).into();
                    }
                    let x = self.expr(inner);
                    return match x.key() {
                        Some(k) if known::is_statement_of_fact(k) => p("not_fact").with("x", self.cond(inner)).into(),
                        Some("call" | "call_with" | "call_on" | "call_on_with") => p("says_no").with("x", x).into(),
                        _ => p("is_not_true").with("x", x).into(),
                    };
                }
            }
            "let_condition" => {
                if let (Some(q), Some(v)) = (self.field(n, &["pattern"]), self.field(n, &["value"])) {
                    return p("matches").with("a", self.expr(v)).with("b", self.pattern(q)).into();
                }
            }
            "let_chain" => {
                let mut parts = named(n).into_iter().map(|c| self.cond(c));
                if let Some(first) = parts.next() {
                    return parts.fold(first, |a, b| p("and").with("a", a).with("b", b).into());
                }
            }
            _ => {}
        }
        let x = self.expr(n);
        match x.key() {
            Some(k) if known::is_statement_of_fact(k) => x,
            Some("call" | "call_with" | "call_on" | "call_on_with") => p("says_yes").with("x", x).into(),
            _ if matches!(x, Arg::Code(_)) => x,
            _ => p("is_true").with("x", x).into(),
        }
    }

    pub fn expr(&self, n: Node<'a>) -> Arg {
        self.once(n, false)
    }

    fn expr_inner(&self, n: Node<'a>) -> Arg {
        let t = self.text(n);
        match n.kind() {
            // Names.
            "self" | "this" | "this_expression" => p("self").into(),
            "none" | "null" | "nil" | "null_literal" | "undefined" | "nullptr" => p("nothing").into(),
            "true" => p("yes").into(),
            "false" => p("no").into(),
            "boolean_literal" => p(if t == "true" { "yes" } else { "no" }).into(),
            _ if n.kind().ends_with("identifier")
                && !matches!(n.kind(), "scoped_identifier" | "scoped_type_identifier" | "qualified_identifier") =>
            {
                match t {
                    "self" | "this" => p("self").into(),
                    "gameObject" if self.unity => p("self").into(),
                    "null" | "None" | "nil" | "undefined" | "NULL" | "nullptr" => p("nothing").into(),
                    "delta" | "dt" | "DeltaTime" | "deltaTime" | "_delta" => p("frame_time").into(),
                    "INF" | "Infinity" => p("infinity").into(),
                    _ => name(t),
                }
            }
            "name" | "dotted_name" | "predefined_type" | "primitive_type" | "type" => name(last_part(t)),
            "generic_name" | "generic_type" | "template_type" | "template_function" => name(strip_generic(t)),

            // Values.
            "integer" | "float" | "number" | "integer_literal" | "real_literal" | "float_literal"
            | "number_literal" => Arg::Value(clean_number(t)),
            "negative_literal" => Arg::Value(t.to_string()),
            "string"
            | "string_literal"
            | "template_string"
            | "interpolated_string_expression"
            | "verbatim_string_literal"
            | "raw_string_literal"
            | "char_literal"
            | "character_literal"
            | "string_name"
            | "node_path"
            | "concatenated_string"
            | "system_lib_string" => self.string(n),
            "get_node" => p("node").with("x", name(t.trim_start_matches(['$', '%']).trim_matches('"'))).into(),
            "regex" => p("pattern_text").with("x", Arg::Code(shorten(t))).into(),

            // Wrappers.
            "parenthesized_expression" | "condition_clause" if named(n).len() == 1 => {
                let x = self.expr(named(n)[0]);
                match x.key() {
                    Some("plus" | "minus" | "times_by" | "divided" | "and" | "or" | "ternary") => {
                        p("group").with("x", x).into()
                    }
                    _ => x,
                }
            }
            "argument" => match named(n).last() {
                Some(x) if named(n).len() == 1 => self.arg(*x),
                Some(x) => match self.field(n, &["name"]) {
                    Some(k) if k.id() != x.id() => {
                        p("pair").with("k", name(self.text(k))).with("v", self.arg(*x)).into()
                    }
                    _ => self.arg(*x),
                },
                None => self.code(n),
            },
            "reference_expression"
            | "try_expression"
            | "non_null_expression"
            | "pointer_expression"
            | "expression_statement"
            | "as_expression"
            | "satisfies_expression"
            | "cast_expression"
            | "type_cast_expression"
            | "type_assertion"
            | "checked_expression"
            | "constant_pattern"
            | "ref_expression"
            | "match_pattern"
            | "variable_list"
            | "with_clause"
            | "with_item"
            | "declaration_expression" => {
                let inner = self
                    .field(n, &["value", "argument", "expression"])
                    .or_else(|| named(n).into_iter().find(|c| c.kind() != "mutable_specifier"));
                match inner {
                    Some(_) if matches!(n.kind(), "variable_list" | "with_clause") && named(n).len() > 1 => {
                        self.list(&named(n))
                    }
                    Some(i) => self.expr(i),
                    None => self.code(n),
                }
            }
            "expression_list" | "pattern_list" => self.list(&named(n)),
            "as_pattern" | "variable_declaration" => match named(n)[..] {
                [x, alias] => p("called").with("x", self.expr(x)).with("name", self.expr(alias)).into(),
                _ => self.code(n),
            },
            "as_pattern_target" | "variable_declarator" => match named(n).first() {
                Some(c) => self.expr(*c),
                None => name(t),
            },
            "keyword_argument" | "named_argument" | "pair" | "field_initializer" | "field" => {
                let k = self.field(n, &["name", "key", "field"]).or_else(|| {
                    (self.lang == Lang::GdScript)
                        .then(|| self.field(n, &["left"]).or_else(|| named(n).into_iter().next()))
                        .flatten()
                });
                let v = self.field(n, &["value", "right"]);
                match (k, v) {
                    (Some(k), Some(v)) => {
                        let k = if k.kind().contains("identifier") { name(self.text(k)) } else { self.expr(k) };
                        p("pair").with("k", k).with("v", self.arg(v)).into()
                    }
                    (None, Some(v)) => self.arg(v),
                    _ => self.code(n),
                }
            }
            "method_definition" => name(self.field(n, &["name"]).map_or(t, |c| self.text(c))),
            "shorthand_field_initializer" => name(strip_generic(t)),
            "spread_element" | "list_splat" | "dictionary_splat" => match named(n).first() {
                Some(x) => p("everything_in").with("x", self.expr(*x)).into(),
                None => self.code(n),
            },

            // Operators.
            "binary_expression" | "binary_operator" | "boolean_operator" | "comparison_operator" => self.operation(n),
            "unary_expression" | "unary_operator" | "not_operator" | "prefix_unary_expression" => {
                let Some(x) = self.field(n, &["argument", "operand"]).or_else(|| named(n).into_iter().last()) else {
                    return self.code(n);
                };
                match self.operator(n) {
                    "-" if matches!(
                        x.kind(),
                        "integer"
                            | "float"
                            | "number"
                            | "integer_literal"
                            | "real_literal"
                            | "float_literal"
                            | "number_literal"
                    ) =>
                    {
                        Arg::Value(format!("-{}", clean_number(self.text(x))))
                    }
                    "-" => p("opposite").with("x", self.expr(x)).into(),
                    "+" | "*" | "&" => self.expr(x),
                    "!" | "not" => self.cond(n),
                    "#" => p("size").with("x", self.expr(x)).into(),
                    _ => self.code(n),
                }
            }

            // Reaching into things.
            "attribute" if self.lang == Lang::GdScript => self.gd_attribute(n, usize::MAX),
            "member_expression"
            | "attribute"
            | "member_access_expression"
            | "field_expression"
            | "dot_index_expression"
            | "conditional_access_expression"
            | "scoped_identifier"
            | "qualified_name"
            | "scoped_type_identifier"
            | "qualified_identifier" => self.member(n),
            "subscript_expression"
            | "subscript"
            | "element_access_expression"
            | "index_expression"
            | "bracket_index_expression" => self.index(n),

            // Calls and new things.
            "new_expression" | "object_creation_expression" | "implicit_object_creation_expression" => {
                match self.new_call(n) {
                    Some(call) => known::value(self, &call).unwrap_or_else(|| {
                        let args: Vec<Arg> = call.args.iter().map(|a| self.arg(*a)).collect();
                        if args.is_empty() {
                            p("new").with("x", name(call.name)).into()
                        } else {
                            p("new_with").with("x", name(call.name)).with("args", capped(args)).into()
                        }
                    }),
                    None => self.code(n),
                }
            }
            "struct_expression" => {
                let title = self.field(n, &["name"]).map_or("", |c| self.text(c));
                let fields = self.field(n, &["body"]).map(named).unwrap_or_default();
                if fields.is_empty() {
                    p("new").with("x", name(last_part(title))).into()
                } else {
                    p("new_with").with("x", name(last_part(title))).with("args", self.list(&fields)).into()
                }
            }
            "await_expression" | "await" => match named(n).first() {
                Some(x) => p("await_value").with("x", self.expr(*x)).into(),
                None => self.code(n),
            },

            // Collections.
            "list"
            | "array"
            | "array_expression"
            | "tuple"
            | "tuple_expression"
            | "set"
            | "initializer_list"
            | "collection_expression"
            | "initializer_expression"
            | "array_pattern"
            | "tuple_pattern"
            | "tuple_literal" => {
                let items = named(n);
                if items.is_empty() {
                    p("empty_list").into()
                } else {
                    p("list_of").with("items", self.list(&items)).into()
                }
            }
            "array_creation_expression" | "implicit_array_creation_expression" => {
                match self.child(n, &["initializer_expression"]) {
                    Some(i) => self.expr(i),
                    None => p("empty_list").into(),
                }
            }
            "object" | "dictionary" | "table_constructor" | "object_pattern" => {
                let items: Vec<Node> = named(n).into_iter().filter(|c| !is_comment(*c)).collect();
                if items.is_empty() {
                    return p("empty_details").into();
                }
                let plain_list = n.kind() == "table_constructor" && self.field(items[0], &["name"]).is_none();
                let key = if plain_list { "list_of" } else { "details" };
                p(key).with("items", self.list(&items)).into()
            }
            "list_comprehension" | "generator_expression" | "set_comprehension" => {
                let Some(body) = self.field(n, &["body"]) else { return self.code(n) };
                let (mut out, mut only): (Option<Phrase>, Option<Arg>) = (None, None);
                for c in named(n) {
                    match (c.kind(), self.field(c, &["left"]), self.field(c, &["right"])) {
                        ("for_in_clause", Some(l), Some(r)) => {
                            let next = match out.take() {
                                None => p("list_built").with("x", self.expr(body)),
                                Some(before) => p("and_each").with("x", before),
                            };
                            out = Some(next.with("item", self.loop_vars(l)).with("list", self.expr(r)));
                        }
                        ("if_clause", ..) => {
                            let Some(x) = named(c).first().map(|x| self.cond(*x)) else { continue };
                            only = Some(match only.take() {
                                None => x,
                                Some(before) => p("and").with("a", before).with("b", x).into(),
                            });
                        }
                        _ => {}
                    }
                }
                match (out, only) {
                    (Some(x), Some(cond)) => p("only_if").with("x", x).with("cond", cond).into(),
                    (Some(x), None) => x.into(),
                    _ => self.code(n),
                }
            }
            "range_expression" => match named(n)[..] {
                [a, b] => p("span").with("a", self.expr(a)).with("b", self.expr(b)).into(),
                _ => self.code(n),
            },

            // Choices and small recipes.
            "conditional_expression" | "ternary_expression" => {
                let kids = named(n);
                let (yes, c, no) = if self.lang == Lang::Python && kids.len() == 3 {
                    (kids[0], kids[1], kids[2])
                } else {
                    match (
                        self.field(n, &["consequence", "left"]),
                        self.field(n, &["condition"]),
                        self.field(n, &["alternative", "right"]),
                    ) {
                        (Some(a), Some(b), Some(c)) => (a, b, c),
                        _ => return self.code(n),
                    }
                };
                p("ternary").with("a", self.expr(yes)).with("cond", self.cond(c)).with("b", self.expr(no)).into()
            }
            "if_expression" => self.simple_if(n).unwrap_or_else(|| self.code(n)),
            _ if is_function(n) => {
                if self.function_body(n).is_some() {
                    return p("steps_below").into();
                }
                match self.field(n, &["body"]).or_else(|| named(n).into_iter().last()) {
                    Some(b) => {
                        if let Some(c) = self.call(b)
                            && let Some(s) = known::statement(self, &c)
                        {
                            return p("small_steps").with("x", Arg::Inline(Box::new(s))).into();
                        }
                        p("small_recipe").with("x", self.expr(b)).into()
                    }
                    None => self.code(n),
                }
            }
            "macro_invocation" => self.macro_value(n),
            _ => match self.call(n) {
                Some(call) => self.call_value(&call),
                None => self.code(n),
            },
        }
    }

    /// Rust's `if a { b } else { c }` used as a value.
    fn simple_if(&self, n: Node<'a>) -> Option<Arg> {
        let only = |b: Node<'a>| {
            let b = if b.kind() == "else_clause" { named(b).into_iter().next()? } else { b };
            let inner = named(b);
            (inner.len() == 1 && !inner[0].kind().ends_with("statement")).then(|| inner[0])
        };
        if n.kind() != "if_expression" {
            return None;
        }
        let a = only(self.field(n, &["consequence"])?)?;
        let b = only(self.field(n, &["alternative"])?)?;
        let c = self.field(n, &["condition"])?;
        Some(p("ternary").with("a", self.expr(a)).with("cond", self.cond(c)).with("b", self.expr(b)).into())
    }

    fn operation(&self, n: Node<'a>) -> Arg {
        let Some((l, op, r)) = self.binary(n) else { return self.code(n) };
        let key = match op {
            "+" => "plus",
            "-" => "minus",
            "*" => "times_by",
            "/" => "divided",
            "//" => "divided_whole",
            "%" => "remainder",
            "**" => "power",
            // Everywhere else this sign means something no plain sentence covers.
            "^" if self.lang == Lang::Lua => "power",
            "==" | "===" | "is" => "equal",
            "!=" | "!==" | "~=" | "is not" => "not_equal",
            "<" => "less",
            ">" => "greater",
            "<=" => "at_most",
            ">=" => "at_least",
            "in" => "is_in",
            "not in" => "not_in",
            "&&" | "and" | "||" | "or" => {
                // `name || "guest"` picks a value; between facts it is a condition.
                let (a, b) = (self.expr(l), self.expr(r));
                let fact = |x: &Arg| x.key().is_some_and(known::is_statement_of_fact);
                if matches!(op, "||" | "or") && !fact(&a) && !fact(&b) {
                    return p("fallback").with("a", a).with("b", b).into();
                }
                return self.cond(n);
            }
            "??" => "fallback",
            ".." => return Arg::Phrase(Box::new(p("joined").with("a", self.expr(l)).with("b", self.expr(r)))),
            _ => return self.code(n),
        };
        // "is player nothing" reads better as its own phrase.
        let right = self.expr(r);
        if right.key() == Some("nothing") {
            match key {
                "equal" => return p("missing").with("x", self.expr(l)).into(),
                "not_equal" => return p("exists").with("x", self.expr(l)).into(),
                _ => {}
            }
        }
        if key == "remainder" && self.text(r) == "2" {
            return p("remainder").with("a", self.expr(l)).with("b", right).into();
        }
        p(key).with("a", self.expr(l)).with("b", right).into()
    }

    fn string(&self, n: Node<'a>) -> Arg {
        let holes: Vec<Node> =
            named(n).into_iter().filter(|c| matches!(c.kind(), "interpolation" | "template_substitution")).collect();
        let t = self.text(n);
        // In front of the quote there can be letters and signs: `f"`, `r#"`, `$@"`, `&"`.
        let quote = t
            .find(['"', '\'', '`'])
            .filter(|i| t[..*i].chars().all(|c| c.is_ascii_alphanumeric() || "#$@&^".contains(c)));
        let (open, inner_end) = match quote {
            None => (0, t.len()),
            Some(i) => {
                let q = t[i..].chars().next().unwrap_or('"');
                let run = t[i..].chars().take_while(|c| *c == q).count();
                // Two quotes in a row are an empty text, three open a long one.
                let wide = if run >= 3 { 3 } else { 1 };
                if run == 2 || run >= 6 {
                    return p("empty_text").into();
                }
                let hashes = if self.lang == Lang::Rust { t[..i].matches('#').count() } else { 0 };
                let close = t.len().saturating_sub(hashes + wide);
                let closed = close >= i + wide && t.is_char_boundary(close) && t[close..].starts_with(q);
                (i + wide, if closed { close } else { t.trim_end_matches(q).len() })
            }
        };
        if inner_end <= open {
            return p("empty_text").into();
        }
        let start = n.start_byte() + open;
        let end = n.start_byte() + inner_end;
        if holes.is_empty() {
            return Arg::Value(format!("“{}”", shorten(&self.src[start..end])));
        }
        let mut parts = vec![Arg::Value("“".into())];
        let mut at = start;
        for h in holes {
            if h.start_byte() >= at {
                parts.push(Arg::Value(one_line(&self.src[at..h.start_byte()])));
            }
            let inside = named(h).into_iter().find(|x| !x.kind().starts_with("interpolation_"));
            parts.push(inside.map_or_else(|| self.code(h), |x| self.expr(x)));
            at = h.end_byte();
        }
        if end > at {
            parts.push(Arg::Value(one_line(&self.src[at..end])));
        }
        parts.push(Arg::Value("”".into()));
        Arg::Seq(parts)
    }

    fn member(&self, n: Node<'a>) -> Arg {
        let obj = self.field(n, &["object", "expression", "value", "argument", "table", "path", "scope", "qualifier"]);
        let prop = self.field(n, &["attribute", "property", "name", "field"]);
        let (Some(obj), Some(prop)) = (obj, prop) else { return name(last_part(self.text(n))) };
        self.reach(self.expr(obj), self.text(obj), self.text(prop))
    }

    /// `obj.prop` in words.
    fn reach(&self, obj: Arg, obj_text: &str, prop: &str) -> Arg {
        if let Some(k) = known::property(obj_text, prop) {
            return k;
        }
        if matches!(obj_text, "self" | "this" | "super" | "base") {
            return name(prop);
        }
        if matches!(prop, "length" | "Count" | "Length") {
            return p("size").with("x", obj).into();
        }
        // `State.IDLE`: one choice out of a set.
        let upper = |s: &str| last_part(s).chars().next().is_some_and(char::is_uppercase);
        if upper(obj_text) && upper(prop) && !obj_text.contains('(') {
            return p("option").with("x", name(prop)).with("of", name(last_part(obj_text))).into();
        }
        p("of").with("x", name(prop)).with("obj", obj).into()
    }

    fn index(&self, n: Node<'a>) -> Arg {
        let kids = named(n);
        let obj = self.field(n, &["object", "value", "expression", "table", "argument"]).or(kids.first().copied());
        let at = self
            .field(n, &["index", "field", "indices"])
            .or_else(|| self.fields(n, "subscript").into_iter().next())
            .or(kids.last().copied());
        let several = self.fields(n, "subscript");
        let (Some(o), Some(i)) = (obj, at) else { return self.code(n) };
        if o.id() == i.id() || i.kind() == "slice" {
            return self.code(n);
        }
        let at = match i.kind() {
            "bracketed_argument_list" | "subscript_argument_list" | "subscript_arguments" => named(i),
            _ if several.len() > 1 => several,
            _ => vec![i],
        };
        p("item_of").with("i", self.list(&at)).with("list", self.expr(o)).into()
    }

    /// GDScript keeps `a.b(c).d` as one flat list. Reads its first `count` parts.
    fn gd_attribute(&self, n: Node<'a>, count: usize) -> Arg {
        let kids = named(n);
        let Some(first) = kids.first() else { return self.code(n) };
        let mut out = self.expr(*first);
        for k in kids.iter().take(count).skip(1) {
            let so_far = &self.src[n.start_byte()..k.start_byte()];
            let so_far = so_far.trim_end_matches('.');
            out = match k.kind() {
                "attribute_call" => match self.gd_call(n, *k, out.clone(), so_far) {
                    Some(c) => self.call_value(&c),
                    None => return self.code(n),
                },
                "attribute_subscript" => {
                    let parts = named(*k);
                    match (parts.first(), self.field(*k, &["arguments"]).map(named)) {
                        (Some(q), Some(i)) if !i.is_empty() => p("item_of")
                            .with("i", self.expr(i[0]))
                            .with("list", self.reach(out, so_far, self.text(*q)))
                            .into(),
                        _ => return self.code(n),
                    }
                }
                _ => self.reach(out, so_far, self.text(*k)),
            };
        }
        out
    }

    fn gd_call(&self, _n: Node<'a>, k: Node<'a>, obj: Arg, obj_text: &str) -> Option<Call<'a>> {
        let title = named(k).into_iter().next()?;
        let on_self = matches!(obj_text, "self" | "super");
        Some(Call {
            obj: (!on_self).then_some(obj),
            obj_text: obj_text.to_string(),
            name: self.text(title).to_string(),
            args: self.field(k, &["arguments"]).map(named).unwrap_or_default(),
            generic: None,
        })
    }

    /// `new Enemy(3)` seen as a call named `Enemy`.
    fn new_call(&self, n: Node<'a>) -> Option<Call<'a>> {
        if !matches!(n.kind(), "new_expression" | "object_creation_expression" | "implicit_object_creation_expression")
        {
            return None;
        }
        let title = self.field(n, &["constructor", "type"]).map_or("", |c| self.text(c));
        Some(Call {
            obj: None,
            obj_text: String::new(),
            name: last_part(strip_generic(title)).to_string(),
            args: self.field(n, &["arguments"]).map(|a| self.arguments(a)).unwrap_or_default(),
            generic: None,
        })
    }

    fn arguments(&self, a: Node<'a>) -> Vec<Node<'a>> {
        if a.kind() == "generator_expression" || a.kind() == "template_string" {
            return vec![a];
        }
        named(a)
            .into_iter()
            .filter(|c| !is_comment(*c))
            .map(|c| match c.kind() {
                "argument" if named(c).len() == 1 => named(c)[0],
                _ => c,
            })
            .collect()
    }

    pub fn call(&self, n: Node<'a>) -> Option<Call<'a>> {
        match n.kind() {
            "attribute" if self.lang == Lang::GdScript => {
                let kids = named(n);
                let last = *kids.last()?;
                if last.kind() != "attribute_call" || kids.len() < 2 {
                    return None;
                }
                let so_far = self.src[n.start_byte()..last.start_byte()].trim_end_matches('.');
                self.gd_call(n, last, self.gd_attribute(n, kids.len() - 1), so_far)
            }
            "call" | "call_expression" | "invocation_expression" | "function_call" | "base_call" => {
                let f = self.field(n, &["function", "name"]).or_else(|| named(n).into_iter().next())?;
                let args = self.field(n, &["arguments"]).map(|a| self.arguments(a)).unwrap_or_default();
                let generic = |x: Node<'a>| {
                    let t = self.text(x);
                    let (a, b) = (t.find('<')?, t.rfind('>')?);
                    (a < b).then(|| t[a + 1..b].to_string())
                };
                let obj = self.field(f, &["object", "expression", "value", "argument", "table", "path", "scope"]);
                let title = self.field(f, &["attribute", "property", "field", "method", "name"]);
                if let (Some(o), Some(t)) = (obj, title) {
                    let obj_text = self.text(o);
                    let on_self = matches!(obj_text, "self" | "this" | "super" | "base" | "Self" | "super()");
                    return Some(Call {
                        obj: (!on_self).then(|| self.expr(o)),
                        obj_text: obj_text.to_string(),
                        name: strip_generic(self.text(t)).to_string(),
                        args,
                        generic: generic(t),
                    });
                }
                if !f.kind().contains("identifier")
                    && !matches!(
                        f.kind(),
                        "generic_name" | "super" | "name" | "template_function" | "import" | "generic_function"
                    )
                {
                    return None;
                }
                Some(Call {
                    obj: None,
                    obj_text: String::new(),
                    name: strip_generic(self.text(f)).to_string(),
                    args,
                    generic: generic(f),
                })
            }
            "macro_invocation" => {
                let title = self.text(self.field(n, &["macro"])?);
                Some(Call {
                    obj: None,
                    obj_text: String::new(),
                    name: format!("{}!", last_part(title)),
                    args: self.child(n, &["token_tree"]).into_iter().collect(),
                    generic: None,
                })
            }
            _ => None,
        }
    }

    pub fn call_value(&self, call: &Call<'a>) -> Arg {
        if let Some(v) = known::value(self, call) {
            return v;
        }
        let args: Vec<Arg> = call.args.iter().map(|a| self.arg(*a)).collect();
        let who = name(call.name.clone());
        // `Player(3)` in Python and `Vec2(1, 2)` in C++ make a new thing.
        let makes = call.obj.is_none()
            && matches!(self.lang, Lang::Python | Lang::Cpp | Lang::GdScript)
            && call.name.chars().next().is_some_and(char::is_uppercase)
            && call.name.chars().any(char::is_lowercase);
        match (&call.obj, args.is_empty()) {
            _ if makes && args.is_empty() => p("new").with("x", who),
            _ if makes => p("new_with").with("x", who).with("args", capped(args)),
            (None, true) => p("call").with("x", who),
            (None, false) => p("call_with").with("x", who).with("args", capped(args)),
            (Some(o), true) => p("call_on").with("obj", o.clone()).with("x", who),
            (Some(o), false) => p("call_on_with").with("obj", o.clone()).with("x", who).with("args", capped(args)),
        }
        .into()
    }

    /// Rust macros hold loose tokens, not a tree, so only common ones are read.
    fn macro_value(&self, n: Node<'a>) -> Arg {
        let Some(call) = self.call(n) else { return self.code(n) };
        let inside = call.args.first().map_or("", |a| self.text(*a));
        let inside = inside.get(1..inside.len().saturating_sub(1)).unwrap_or("").trim();
        match call.name.as_str() {
            "vec!" if inside.is_empty() => p("empty_list").into(),
            "vec!" if !inside.contains(['(', '[', '{', ';']) => {
                let items = inside.split(',').map(str::trim).filter(|s| !s.is_empty());
                let items = items
                    .map(|s| {
                        if s.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '"') {
                            Arg::Value(clean_number(s))
                        } else {
                            name(s)
                        }
                    })
                    .collect();
                p("list_of").with("items", capped(items)).into()
            }
            "format!" => self.format_text(inside),
            _ => self.code(n),
        }
    }

    /// `"{} exploded", self.name` as text with its holes filled.
    pub fn format_text(&self, inside: &str) -> Arg {
        let inside = inside.trim();
        let Some(rest) = inside.strip_prefix('"') else {
            return Arg::Code(shorten(inside));
        };
        let mut skip = false;
        let close = rest.char_indices().find(|(_, c)| {
            let done = *c == '"' && !skip;
            skip = *c == '\\' && !skip;
            done
        });
        let Some((close, _)) = close else { return Arg::Code(shorten(inside)) };
        let mut values = rest[close + 1..].split(',').map(str::trim).filter(|s| !s.is_empty());
        let mut parts = vec![Arg::Value("“".into())];
        let mut text = &rest[..close];
        while let Some(open) = text.find('{') {
            let Some(end) = text[open..].find('}') else { break };
            parts.push(Arg::Value(text[..open].replace("\\\"", "\"")));
            let hole = text[open + 1..open + end].split(':').next().unwrap_or("");
            let raw = if hole.is_empty() { values.next().unwrap_or("?") } else { hole };
            let simple = raw.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
            parts.push(if simple { name(last_part(raw)) } else { Arg::Code(shorten(raw)) });
            text = &text[open + end + 1..];
        }
        parts.push(Arg::Value(format!("{}”", text.replace("\\\"", "\""))));
        Arg::Seq(parts)
    }
}

fn strip(t: &str) -> &str {
    t.trim_matches(|c: char| c == '(' || c == ')' || c.is_whitespace())
}

fn strip_generic(t: &str) -> &str {
    t.split('<').next().unwrap_or(t).trim()
}

pub(crate) fn last_part(t: &str) -> &str {
    t.rsplit(['.', ':']).next().unwrap_or(t)
}

fn one_line(t: &str) -> String {
    let flat = t.replace("\\n", " ").replace(['\n', '\t'], " ");
    flat.replace("{{", "{").replace("}}", "}")
}

pub(crate) fn shorten(t: &str) -> String {
    let flat = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 72 {
        return flat;
    }
    let cut: String = flat.chars().take(70).collect();
    format!("{cut}…")
}

fn clean_number(t: &str) -> String {
    let t = t.replace('_', "");
    if ["0x", "0X", "0b", "0B", "0o", "0O"].iter().any(|s| t.starts_with(s)) {
        return t;
    }
    for suffix in ["f32", "f64", "i32", "u32", "i64", "u64", "usize", "u8"] {
        if let Some(s) = t.strip_suffix(suffix) {
            return s.to_string();
        }
    }
    t.trim_end_matches(['f', 'F', 'd', 'm', 'M', 'L', 'l', 'u', 'U', 'n']).to_string()
}

fn capped(mut items: Vec<Arg>) -> Arg {
    const MOST: usize = 6;
    if items.len() == 1 {
        return items.remove(0);
    }
    if items.len() > MOST + 1 {
        let more = items.len() - MOST;
        items.truncate(MOST);
        items.push(p("more").with("n", Arg::Value(more.to_string())).into());
    }
    Arg::List(items)
}

pub(crate) fn comment_words(t: &str) -> String {
    let lines = t.lines().map(|l| {
        let l = l.trim();
        let l = l.trim_start_matches(['/', '#', '*', '!']);
        let l = l.strip_prefix("--[[").or_else(|| l.strip_prefix("--")).unwrap_or(l);
        l.trim_end_matches("*/").trim_end_matches("]]").trim()
    });
    let text = lines.filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    // XML tags in C# doc comments, and lines such as `======`.
    let mut out = String::new();
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' if text.contains("summary>") => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    if out.chars().any(char::is_alphanumeric) { out.trim().to_string() } else { String::new() }
}

/// How many places in a file do not follow the rules of its programming language.
pub fn faults(source: &str, lang: Lang) -> usize {
    let mut parser = Parser::new();
    if lang == Lang::Html || lang.grammar().is_none_or(|g| parser.set_language(&g).is_err()) {
        return 0;
    }
    let Some(tree) = parser.parse(source, None) else { return 0 };
    let mut count = 0;
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if n.is_error() || n.is_missing() {
            count += 1;
        }
        if n.has_error() {
            stack.extend((0..n.child_count()).filter_map(|i| n.child(i)));
        }
    }
    if matches!(lang, Lang::Python | Lang::GdScript) { count + crooked(source, lang) } else { count }
}

/// Lines that are not as far in as the ones above them ask for. Python and GDScript refuse to run
/// those, but the grammars read past them.
fn crooked(source: &str, lang: Lang) -> usize {
    let quiet = tokens(source, Some(lang)).into_iter().filter(|(_, t)| matches!(t, Token::Comment | Token::Text));
    let mut quiet = quiet.map(|(r, _)| r).peekable();
    let (mut count, mut open, mut colon, mut goes_on) = (0, 0usize, false, false);
    let mut stack: Vec<&str> = vec![""];
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let (start, end) = (at, at + line.len());
        at = end;
        while quiet.peek().is_some_and(|r| r.end <= start) {
            quiet.next();
        }
        let inside = quiet.peek().is_some_and(|r| r.start < start);
        // The line without its texts and comments. A text leaves a sign behind.
        let mut bare = String::new();
        let mut i = start;
        while i < end {
            match quiet.peek() {
                Some(r) if r.start < end => {
                    bare.push_str(&source[i.min(r.start)..r.start]);
                    if !source[r.clone()].starts_with('#') {
                        bare.push('x');
                    }
                    i = r.end.max(i);
                    if r.end > end {
                        break;
                    }
                    quiet.next();
                }
                _ => {
                    bare.push_str(&source[i..end]);
                    i = end;
                }
            }
        }
        let words = bare.trim();
        if words.is_empty() {
            continue;
        }
        if open == 0 && !goes_on && !inside {
            let space = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
            let top = stack.last().copied().unwrap_or("");
            if space.len() > top.len() && space.starts_with(top) {
                count += usize::from(!colon);
                stack.push(space);
            } else {
                count += usize::from(colon);
                while stack.len() > 1 && stack.last().is_some_and(|t| t.len() > space.len()) {
                    stack.pop();
                }
                count += usize::from(stack.last() != Some(&space));
            }
        }
        for c in words.chars() {
            match c {
                '(' | '[' | '{' => open += 1,
                ')' | ']' | '}' => open = open.saturating_sub(1),
                _ => {}
            }
        }
        goes_on = words.ends_with('\\');
        colon = open == 0 && words.ends_with(':');
    }
    count + usize::from(colon)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Comment,
    Text,
    Number,
    Keyword,
}

/// The parts of a file worth colouring, in order.
pub fn tokens(source: &str, lang: Option<Lang>) -> Vec<(Range<usize>, Token)> {
    let mut parser = Parser::new();
    let Some(lang) = lang else { return vec![] };
    if let Lang::Other(name) = lang {
        return crate::outline::tokens(source, name);
    }
    if lang.grammar().is_none_or(|g| parser.set_language(&g).is_err()) {
        return vec![];
    }
    if lang == Lang::Html {
        let scripts = script_ranges(source);
        if scripts.is_empty() {
            return crate::outline::tokens(source, lang.name());
        }
        if parser.set_included_ranges(&scripts).is_err() {
            return vec![];
        }
    }
    let Some(tree) = parser.parse(source, None) else { return vec![] };
    let mut out = vec![];
    let mut cursor = tree.walk();
    loop {
        let n = cursor.node();
        let kind = n.kind();
        let token = if is_comment(n) {
            Some(Token::Comment)
        } else if kind.contains("string") && n.is_named() && kind != "string_name" || kind.starts_with("char") {
            Some(Token::Text)
        } else if n.child_count() == 0
            && (kind.contains("integer") || kind.contains("float") || kind.contains("number") || kind == "real_literal")
        {
            Some(Token::Number)
        } else if !n.is_named() && kind.len() > 1 && kind.chars().all(|c| c.is_ascii_alphabetic() || c == '_') {
            Some(Token::Keyword)
        } else {
            None
        };
        if let Some(t) = token {
            out.push((n.byte_range(), t));
        }
        if token.is_none() && cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return out;
            }
        }
    }
}
