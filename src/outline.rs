//! Reading languages VibeLens has no grammar for.
//!
//! People and formatters lay code out in much the same way everywhere: what belongs to a line
//! sits further in below it. That is enough to split a file into blocks and steps, which is
//! what an AI needs to put them into words. Only names are read here. What a line means is
//! never guessed, so without an AI it stays code.

use crate::reader::{Kind, Segment, Token, comment_words, name, p, shorten};
use crate::words::Arg;
use std::ops::Range;

const MAX_DEPTH: usize = 40;

/// How comments start in a language.
fn comment_marks(lang: &str) -> &'static [&'static str] {
    match lang {
        "Ruby" | "Shell" | "PowerShell" | "Elixir" | "R" | "Perl" | "Julia" | "Nim" | "Makefile" | "Dockerfile"
        | "GraphQL" | "CMake" => &["#"],
        "PHP" | "Terraform" => &["//", "#"],
        "SQL" | "Haskell" => &["--"],
        "Clojure" | "Assembly" => &[";"],
        "Erlang" => &["%"],
        "Visual Basic" => &["'"],
        "Batch" => &["::", "REM ", "rem "],
        "HTML" => &[],
        _ => &["//"],
    }
}

/// Comments that go on until an end mark.
fn long_comments(lang: &str) -> &'static [(&'static str, &'static str)] {
    match lang {
        "Haskell" => &[("{-", "-}")],
        "PowerShell" => &[("<#", "#>")],
        "Ruby" | "Shell" | "Elixir" | "R" | "Perl" | "Julia" | "Nim" | "Makefile" | "Dockerfile" | "GraphQL"
        | "CMake" | "Clojure" | "Erlang" | "Visual Basic" | "Batch" => &[],
        "HTML" | "Vue" | "Svelte" | "Astro" => &[("<!--", "-->"), ("/*", "*/")],
        _ => &[("/*", "*/")],
    }
}

struct Line<'a> {
    /// Without the space around it.
    text: &'a str,
    at: usize,
    indent: usize,
}

struct Outline<'a> {
    src: &'a str,
    lang: &'static str,
    lines: Vec<Line<'a>>,
}

pub fn read(src: &str, lang: &'static str) -> Vec<Segment> {
    let mut at = 0;
    let mut lines = vec![];
    for whole in src.split_inclusive('\n') {
        let text = whole.trim();
        let before = whole.len() - whole.trim_start().len();
        let indent = whole[..before].chars().map(|c| if c == '\t' { 4 } else { 1 }).sum();
        lines.push(Line { text, at: at + if text.is_empty() { 0 } else { before }, indent });
        at += whole.len();
    }
    let o = Outline { src, lang, lines };
    o.group(0, o.lines.len(), 0)
}

impl Outline<'_> {
    fn next(&self, from: usize, end: usize) -> Option<usize> {
        (from..end).find(|i| !self.lines[*i].text.is_empty())
    }

    /// The first line after `from` that is not further in than `indent`.
    fn after_deeper(&self, from: usize, end: usize, indent: usize) -> usize {
        let stop = (from..end).find(|i| !self.lines[*i].text.is_empty() && self.lines[*i].indent <= indent);
        let mut stop = stop.unwrap_or(end);
        while stop > from && self.lines[stop - 1].text.is_empty() {
            stop -= 1;
        }
        stop
    }

    fn seg(&self, kind: Kind, first: usize, last: usize, head: usize, children: Vec<Segment>) -> Segment {
        let end = self.lines[last].at + self.lines[last].text.len();
        let bytes = self.lines[first].at..end;
        let shown = Arg::Code(shorten(self.lines[head].text));
        Segment {
            kind,
            start: first + 1,
            end: last + 1,
            bytes,
            phrase: p("unknown").with("x", shown),
            name: None,
            children,
        }
    }

    /// The last line of the comment that starts here.
    fn comment(&self, i: usize, end: usize) -> Option<usize> {
        let text = self.lines[i].text;
        if let Some((open, close)) = long_comments(self.lang).iter().find(|(open, _)| text.starts_with(open)) {
            let ends = |j: &usize| {
                let t = self.lines[*j].text;
                if *j == i { t[open.len()..].contains(close) } else { t.contains(close) }
            };
            return Some((i..end).find(ends).unwrap_or(end - 1));
        }
        let marks = comment_marks(self.lang);
        let is_one = |t: &str| marks.iter().any(|m| t.starts_with(m));
        is_one(text).then(|| (i..end).take_while(|j| is_one(self.lines[*j].text)).last().unwrap_or(i))
    }

    fn group(&self, from: usize, end: usize, depth: usize) -> Vec<Segment> {
        let mut out: Vec<Segment> = vec![];
        let mut at = from;
        while let Some(i) = self.next(at, end) {
            if let Some(last) = self.comment(i, end) {
                let words =
                    comment_words(&self.src[self.lines[i].at..self.lines[last].at + self.lines[last].text.len()]);
                let words = words.trim_start_matches("<!--").trim_end_matches("-->").trim();
                if !words.is_empty() {
                    let mut note = self.seg(Kind::Note, i, last, i, vec![]);
                    note.phrase = p("note").with("x", Arg::Text(words.to_string()));
                    out.push(note);
                }
                at = last + 1;
                continue;
            }
            if closes(self.lines[i].text) {
                if let Some(last) = out.last_mut().filter(|s| s.kind != Kind::Note) {
                    last.end = i + 1;
                    last.bytes.end = self.lines[i].at + self.lines[i].text.len();
                }
                at = i + 1;
                continue;
            }
            let (segment, next) = self.statement(i, end, depth);
            out.push(segment);
            at = next;
        }
        out
    }

    /// One statement, with whatever belongs to it, and the line after it.
    fn statement(&self, first: usize, end: usize, depth: usize) -> (Segment, usize) {
        let indent = self.lines[first].indent;
        // `@Composable` and the like say something about the line below.
        let mut head = first;
        while self.lines[head].text.starts_with('@')
            && !self.lines[head].text.ends_with('{')
            && let Some(n) = self.next(head + 1, end).filter(|n| self.lines[*n].indent == indent)
            && !closes(self.lines[n].text)
        {
            head = n;
        }
        // `h1,` and `h2 {` share one set of looks.
        while self.lang == "CSS"
            && self.lines[head].text.ends_with(',')
            && let Some(n) = self.next(head + 1, end).filter(|n| self.lines[*n].indent == indent)
        {
            head = n;
        }
        let mut opens = head;
        let mut from = head + 1;
        let mut stop = self.after_deeper(from, end, indent);
        // `fun screen(` ... `) {` and `<button` ... `>` go on before their block begins.
        if stop > from
            && !starts_block(self.lines[head].text)
            && let Some(n) = self.next(stop, end)
            && self.lines[n].indent == indent
            && goes_on(self.lines[n].text)
        {
            opens = n;
            from = n + 1;
            stop = self.after_deeper(from, end, indent);
        }
        // A brace on a line of its own.
        if stop == from
            && let Some(n) = self.next(from, end)
            && self.lines[n].text == "{"
            && self.lines[n].indent == indent
        {
            opens = n;
            from = n + 1;
            stop = self.after_deeper(from, end, indent);
        }
        let last = if stop > from { stop - 1 } else { opens };
        let blocky = opens != head
            || starts_block(self.lines[head].text)
            || (from..stop).any(|i| self.lines[i].text.ends_with('{'));
        let mut children = if blocky && depth < MAX_DEPTH { self.group(from, stop, depth + 1) } else { vec![] };
        // The looks of one thing belong together: colour, size and so on make one step.
        if self.lang == "CSS" && children.iter().all(|c| !self.src[c.bytes.clone()].contains('{')) {
            children.clear();
        }
        let text = self.lines[head].text;
        let (kind, title) = what(text, opens != head || !children.is_empty() || text.contains('{'));
        let mut s = self.seg(kind, first, last, head, children);
        if let Some(t) = title {
            match kind {
                Kind::Blueprint => s.phrase = p("class").with("x", name(&t)),
                Kind::Recipe => s.phrase = p("recipe").with("x", name(&t)),
                _ => {}
            }
            s.name = Some(t);
        }
        (s, last + 1)
    }
}

fn first_word(t: &str) -> &str {
    &t[..t.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(t.len())]
}

/// Lines that only end what came before.
fn closes(t: &str) -> bool {
    if matches!(first_word(t), "end" | "fi" | "done" | "esac") {
        let rest = &t[first_word(t).len()..];
        return rest.is_empty() || rest.starts_with([')', ';', ',', '.', '<', '|']) || rest.starts_with(" <");
    }
    if t.starts_with("</") || matches!(t, ">" | "/>" | ";;" | "*/" | "-->") {
        return true;
    }
    let rest = t.trim_start_matches(['}', ')', ']', ' ']);
    const MORE: [&str; 9] = ["else", "catch", "finally", "elif", "elseif", "elsif", "rescue", "except", "ensure"];
    t.starts_with(['}', ')', ']']) && !MORE.contains(&first_word(rest)) && !(t.starts_with(')') && t.ends_with('{'))
}

fn goes_on(t: &str) -> bool {
    t == ">" || (t.starts_with(')') || t.starts_with(']')) && t.ends_with('{')
}

fn starts_block(t: &str) -> bool {
    const WORDS: [&str; 24] = [
        "def",
        "class",
        "module",
        "if",
        "unless",
        "else",
        "elsif",
        "elif",
        "while",
        "until",
        "for",
        "case",
        "when",
        "begin",
        "rescue",
        "ensure",
        "do",
        "function",
        "defmodule",
        "defp",
        "CREATE",
        "create",
        "SELECT",
        "select",
    ];
    let whole_tag = t.starts_with('<') && t.ends_with('>');
    // Ruby and Elixir blocks: `list.each do |x|`.
    let does = t.ends_with(" do") || t.ends_with('|') && t.contains(" do |");
    t.ends_with(['{', ':'])
        || t.ends_with("->")
        || t.ends_with("=>")
        || t.ends_with(" then")
        || whole_tag
        || does
        || (WORDS.contains(&first_word(t)) && !t.ends_with(['(', ',']))
}

/// What a line does, as far as its first words tell, and the name it gives.
fn what(text: &str, block: bool) -> (Kind, Option<String>) {
    const EXTRA: &[&str] = &[
        "public",
        "private",
        "protected",
        "internal",
        "static",
        "final",
        "abstract",
        "open",
        "override",
        "suspend",
        "inline",
        "async",
        "export",
        "default",
        "data",
        "sealed",
        "inner",
        "operator",
        "pub",
        "mutating",
        "fileprivate",
        "companion",
        "external",
        "synchronized",
        "native",
        "partial",
        "readonly",
        "virtual",
        "infix",
        "tailrec",
        "actual",
        "expect",
        "annotation",
        "value",
        "required",
        "convenience",
        "indirect",
        "local",
    ];
    let mut t = text.trim_start_matches(['}', ')', ' ']);
    while EXTRA.contains(&first_word(t)) && t[first_word(t).len()..].starts_with(' ') {
        t = t[first_word(t).len()..].trim_start();
    }
    let word = first_word(t);
    let rest = t[word.len()..].trim_start();
    match word.to_ascii_lowercase().as_str() {
        "class" | "struct" | "interface" | "object" | "enum" | "trait" | "protocol" | "extension" | "module"
        | "mixin" | "record" | "actor" | "defmodule" | "contract" | "message" | "namespace"
            if block && first_word(rest).starts_with(char::is_alphabetic) =>
        {
            let rest = if first_word(rest) == "class" { rest[5..].trim_start() } else { rest };
            (Kind::Blueprint, Some(first_word(rest).to_string()))
        }
        "type" if rest.contains(" struct") || rest.contains(" interface") => {
            (Kind::Blueprint, Some(first_word(rest).to_string()))
        }
        "fun" | "func" | "fn" | "def" | "defp" | "function" | "sub" | "proc" | "method" => {
            // Go puts the thing it belongs to first: `func (s *Server) Start()`.
            let rest = match rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
                Some((_, r)) if first_word(r.trim_start()).starts_with(char::is_alphabetic) => r.trim_start(),
                _ => rest,
            };
            match before_bracket(rest) {
                "" => (Kind::Do, None),
                n => (Kind::Recipe, Some(n.to_string())),
            }
        }
        "init" | "constructor" if block => (Kind::Recipe, Some(word.to_string())),
        "if" | "else" | "elif" | "elsif" | "elseif" | "unless" | "switch" | "when" | "case" | "match" | "guard"
        | "select"
            if block || rest.is_empty() || !rest.starts_with(['=', '.']) =>
        {
            (Kind::Decision, None)
        }
        "for" | "foreach" | "while" | "repeat" | "loop" | "until" if !rest.starts_with(['=', '.']) => {
            (Kind::Repeat, None)
        }
        "try" | "catch" | "finally" | "rescue" | "ensure" | "defer" | "except" => (Kind::Safety, None),
        "return" | "break" | "continue" | "throw" | "raise" | "exit" => (Kind::Finish, None),
        "import" | "package" | "use" | "using" | "require" | "include" | "from" | "require_once" | "library"
        | "source" => (Kind::Setup, None),
        "val" | "var" | "let" | "const" | "my" => (Kind::Memory, None),
        _ if block && is_recipe(t) => (Kind::Recipe, Some(before_bracket(t).to_string())),
        _ => (Kind::Do, None),
    }
}

/// The name right before the first bracket: `greet` in `String greet(String who)`.
fn before_bracket(t: &str) -> &str {
    let end = t.find(['(', '{', ':', '=', ';']).unwrap_or(t.len());
    let head = t[..end].trim_end();
    let head = if head.ends_with('>') { head.split('<').next().unwrap_or("").trim_end() } else { head };
    let start = head.rfind(|c: char| !c.is_alphanumeric() && c != '_').map_or(0, |i| i + 1);
    // `rfind` gives the start of the character, and names can follow longer ones.
    head.get(start..).unwrap_or("")
}

/// `String greet(String who) {` in Java and its relatives, and `greet() {` in a shell.
fn is_recipe(t: &str) -> bool {
    let Some(bracket) = t.find('(') else { return false };
    let head = &t[..bracket];
    let ends = t.ends_with('{') || t.ends_with(')') || t.ends_with('(') || t.ends_with(',');
    let words = head.split_whitespace().count();
    let shell = words == 1 && t[bracket..].trim_start_matches(['(', ')', ' ']) == "{";
    let plain = !head.contains(['=', '.', '"', '\'', '$', '-', '?', '!']) && !head.starts_with(['<', '@', '#']);
    ends && plain && (words >= 2 || shell) && !before_bracket(t).is_empty()
}

/// Light colouring: comments, texts, numbers and the most common words.
pub fn tokens(src: &str, lang: &'static str) -> Vec<(Range<usize>, Token)> {
    const KEYWORDS: &[&str] = &[
        "abstract",
        "async",
        "await",
        "begin",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "def",
        "default",
        "defer",
        "do",
        "elif",
        "else",
        "elsif",
        "end",
        "enum",
        "esac",
        "export",
        "extends",
        "extension",
        "false",
        "fi",
        "final",
        "finally",
        "fn",
        "for",
        "foreach",
        "fun",
        "func",
        "function",
        "guard",
        "if",
        "implements",
        "import",
        "in",
        "interface",
        "internal",
        "is",
        "let",
        "match",
        "module",
        "namespace",
        "new",
        "nil",
        "null",
        "object",
        "override",
        "package",
        "private",
        "protected",
        "protocol",
        "public",
        "return",
        "self",
        "static",
        "struct",
        "super",
        "suspend",
        "switch",
        "then",
        "this",
        "throw",
        "trait",
        "true",
        "try",
        "type",
        "unless",
        "until",
        "use",
        "using",
        "val",
        "var",
        "void",
        "when",
        "while",
    ];
    let (marks, long) = (comment_marks(lang), long_comments(lang));
    let mut out = vec![];
    let mut at = 0;
    let mut line_stop = 0;
    while let Some(c) = src[at..].chars().next() {
        let rest = &src[at..];
        // Looked for once in each line: some files are a single, very long one.
        if at >= line_stop {
            line_stop = rest.find('\n').map_or(src.len(), |i| at + i.max(1));
        }
        let line_end = line_stop - at;
        // `#` and `//` also turn up inside words and web addresses.
        let fresh = src[..at].chars().next_back().is_none_or(char::is_whitespace);
        let (len, token) = if let Some((open, close)) = long.iter().find(|(o, _)| rest.starts_with(o)) {
            let end = rest[open.len()..].find(close).map_or(rest.len(), |i| i + open.len() + close.len());
            (end, Some(Token::Comment))
        } else if fresh && marks.iter().any(|m| rest.starts_with(m)) {
            (line_end, Some(Token::Comment))
        } else if matches!(c, '"' | '\'' | '`') {
            let mut skip = false;
            let end = rest[1..line_end.max(1)].char_indices().find(|(_, x)| {
                let done = *x == c && !skip;
                skip = *x == '\\' && !skip;
                done
            });
            end.map_or((1, None), |(i, _)| (i + 2, Some(Token::Text)))
        } else if c.is_ascii_digit() {
            let end = rest.find(|x: char| !x.is_ascii_alphanumeric() && x != '.' && x != '_').unwrap_or(rest.len());
            (end, Some(Token::Number))
        } else if c.is_alphabetic() || c == '_' {
            let word = first_word(rest);
            (word.len(), KEYWORDS.contains(&word).then_some(Token::Keyword))
        } else {
            (c.len_utf8(), None)
        };
        if let Some(t) = token {
            out.push((at..at + len, t));
        }
        at += len;
    }
    out
}
