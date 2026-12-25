//! Phrases and phrasebooks.
//!
//! The code reader never writes sentences itself. It produces a [`Phrase`]: a key such as
//! `if` plus its arguments. A [`Phrasebook`] holds one sentence template per key for one
//! human language, so the same reading can be spoken in any language.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    pub key: &'static str,
    pub args: Vec<(&'static str, Arg)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Arg {
    /// A name the author picked, exactly as it is in the code.
    Name(String),
    /// A literal value: a number, or text in quotes.
    Value(String),
    /// Words the author wrote, such as a comment.
    Text(String),
    /// Code that could not be put into words.
    Code(String),
    Phrase(Box<Phrase>),
    /// A whole-sentence phrase used inside another sentence.
    Inline(Box<Phrase>),
    /// Joined as "a, b and c".
    List(Vec<Arg>),
    /// Joined with nothing in between.
    Seq(Vec<Arg>),
}

impl Phrase {
    pub fn new(key: &'static str) -> Self {
        Self { key, args: vec![] }
    }
    pub fn with(mut self, name: &'static str, arg: impl Into<Arg>) -> Self {
        self.args.push((name, arg.into()));
        self
    }
}

impl From<Phrase> for Arg {
    fn from(p: Phrase) -> Self {
        Arg::Phrase(Box::new(p))
    }
}

impl Arg {
    pub fn key(&self) -> Option<&'static str> {
        match self {
            Arg::Phrase(p) => Some(p.key),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Plain,
    Name,
    Value,
    Code,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub role: Role,
}

pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// Like [`plain`], with names in quotes so they stand out without colour.
pub fn quoted(spans: &[Span]) -> String {
    spans.iter().map(|s| if s.role == Role::Name { format!("‘{}’", s.text) } else { s.text.clone() }).collect()
}

/// `take_damage`, `takeDamage` and `TAKE_DAMAGE` all become `take damage`.
pub fn humanise(name: &str) -> String {
    let trimmed = name.trim_matches(|c: char| c == '_' || c == '$' || c == '@' || c == '#');
    let trimmed = trimmed.strip_prefix("m_").unwrap_or(trimmed);
    if trimmed.is_empty() {
        return name.to_string();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut words: Vec<String> = vec![String::new()];
    for (i, &c) in chars.iter().enumerate() {
        if c == '_' || c == '-' {
            words.push(String::new());
            continue;
        }
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1);
        let starts_word = c.is_uppercase()
            && prev.is_some_and(|p| {
                p.is_lowercase()
                    || (p.is_uppercase() && next.is_some_and(|n| n.is_lowercase()))
                    || (p.is_ascii_digit() && next.is_some_and(|n| n.is_lowercase()))
            });
        let starts_number = c.is_ascii_digit() && prev.is_some_and(|p| p.is_lowercase());
        if starts_word || (starts_number && next.is_some_and(|n| n.is_uppercase())) {
            words.push(String::new());
        }
        words.last_mut().unwrap().push(c);
    }
    let shouting = !trimmed.chars().any(|c| c.is_lowercase());
    let words: Vec<String> = words
        .into_iter()
        .filter(|w| !w.is_empty())
        .map(|w| {
            let letters = w.chars().filter(|c| c.is_alphabetic()).count();
            let acronym = letters > 1 && w.chars().all(|c| !c.is_lowercase());
            let dimension = w.len() == 2 && w.ends_with('D') && w.as_bytes()[0].is_ascii_digit();
            if dimension || (acronym && (!shouting || letters <= 2)) { w } else { w.to_lowercase() }
        })
        .collect();
    words.join(" ")
}

/// One human language. `phrases` maps a key to a template such as `If {cond}`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Phrasebook {
    /// The language's own name for itself.
    pub name: String,
    pub phrases: BTreeMap<String, String>,
}

const BUILT_IN: &[(&str, &str)] = &[
    ("en", include_str!("../locales/en.json")),
    ("es", include_str!("../locales/es.json")),
    ("pt", include_str!("../locales/pt.json")),
    ("fr", include_str!("../locales/fr.json")),
    ("de", include_str!("../locales/de.json")),
    ("zh", include_str!("../locales/zh.json")),
    ("ja", include_str!("../locales/ja.json")),
];

pub fn built_in() -> &'static BTreeMap<String, Phrasebook> {
    static BOOKS: OnceLock<BTreeMap<String, Phrasebook>> = OnceLock::new();
    BOOKS.get_or_init(|| {
        BUILT_IN
            .iter()
            .map(|(code, json)| {
                let book =
                    serde_json::from_str(json).unwrap_or_else(|e| panic!("locales/{code}.json is not valid: {e}"));
                (code.to_string(), book)
            })
            .collect()
    })
}

pub fn english() -> &'static Phrasebook {
    &built_in()["en"]
}

/// The `{names}` used in a template.
pub fn placeholders(template: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else { break };
        found.insert(rest[open + 1..open + len].to_string());
        rest = &rest[open + len + 1..];
    }
    found
}

impl Phrasebook {
    /// Compares this phrasebook with the English one.
    pub fn problems(&self) -> Vec<String> {
        let mut out = vec![];
        for (key, text) in &self.phrases {
            match english().phrases.get(key) {
                None => out.push(format!("`{key}` is not a phrase VibeLens uses")),
                Some(en) if placeholders(en) != placeholders(text) => out.push(format!(
                    "`{key}` must use exactly these slots: {:?}, but has {:?}",
                    placeholders(en),
                    placeholders(text)
                )),
                _ => {}
            }
        }
        out
    }

    /// A label of the program itself, or a template without its slots filled.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.phrases.get(key).or_else(|| english().phrases.get(key)).map_or(key, String::as_str)
    }

    /// A label with its slots filled in.
    pub fn fill(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut text = self.get(key).to_string();
        for (name, value) in args {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        text
    }

    pub fn say(&self, phrase: &Phrase) -> Vec<Span> {
        let mut out = vec![];
        self.phrase(phrase, &mut out);
        out
    }

    fn phrase(&self, phrase: &Phrase, out: &mut Vec<Span>) {
        let mut rest = self.get(phrase.key);
        while let Some(open) = rest.find('{') {
            let Some(len) = rest[open..].find('}') else { break };
            push(out, &rest[..open], Role::Plain);
            let slot = &rest[open + 1..open + len];
            if let Some((_, arg)) = phrase.args.iter().find(|(n, _)| *n == slot) {
                self.arg(arg, out);
            }
            rest = &rest[open + len + 1..];
        }
        push(out, rest, Role::Plain);
    }

    fn arg(&self, arg: &Arg, out: &mut Vec<Span>) {
        match arg {
            Arg::Name(raw) => {
                push(out, &humanise(raw), Role::Name);
            }
            Arg::Value(v) => push(out, v, Role::Value),
            Arg::Text(t) => push(out, t, Role::Plain),
            Arg::Code(c) => push(out, c, Role::Code),
            Arg::Phrase(p) => self.phrase(p, out),
            Arg::Inline(p) => {
                let mut inner = vec![];
                self.phrase(p, &mut inner);
                if let Some(first) = inner.first_mut().filter(|s| s.role == Role::Plain) {
                    let mut chars = first.text.chars();
                    if let Some(c) = chars.next() {
                        first.text = c.to_lowercase().chain(chars).collect();
                    }
                }
                inner.iter().for_each(|s| push(out, &s.text, s.role));
            }
            Arg::Seq(items) => items.iter().for_each(|i| self.arg(i, out)),
            Arg::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        let last = i + 1 == items.len();
                        push(out, self.get(if last { "list_last" } else { "list_sep" }), Role::Plain);
                    }
                    self.arg(item, out);
                }
            }
        }
    }
}

fn push(out: &mut Vec<Span>, text: &str, role: Role) {
    if text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(last) if last.role == role => last.text.push_str(text),
        _ => out.push(Span { text: text.to_string(), role }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_words() {
        for (raw, want) in [
            ("take_damage", "take damage"),
            ("takeDamage", "take damage"),
            ("JUMP_FORCE", "jump force"),
            ("_on_timer_timeout", "on timer timeout"),
            ("OnCollisionEnter2D", "on collision enter 2D"),
            ("playerHP", "player HP"),
            ("HTTPServer", "HTTP server"),
            ("m_speed", "speed"),
            ("x", "x"),
            ("_", "_"),
        ] {
            assert_eq!(humanise(raw), want, "{raw}");
        }
    }

    #[test]
    fn every_language_is_complete() {
        for (code, book) in built_in() {
            assert_eq!(book.problems(), Vec::<String>::new(), "{code}");
            let missing: Vec<_> = english().phrases.keys().filter(|k| !book.phrases.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code} is missing {missing:?}");
        }
    }
}
