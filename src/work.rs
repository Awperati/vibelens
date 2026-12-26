//! What an AI does for a person: putting a file into words, and answering a flag.
//! The window and the phone link both use it.

use crate::ai::Ai;
use crate::lang::Lang;
use crate::online;
use crate::reader::{self, Reading};
use crate::store::{Flag, Message, Project, Status, broken};
use crate::translate::{self, Batch, Item};
use crate::words::{Phrasebook, Span};
use std::ops::Range;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

/// Questions sent to an AI at the same time.
pub const AT_A_TIME: usize = 3;

/// Which language to write in: its code for file names, its own name for the AI.
#[derive(Clone, Debug)]
pub struct Tongue {
    pub code: String,
    pub name: String,
}

/// Asks about one part of a file and remembers the answer in the project.
pub fn translate_part(
    project: &Project,
    file: &str,
    (text, reading, items): &(String, Reading, Vec<Item>),
    batch: &Batch,
    ai: &Ai,
    tongue: &Tongue,
) -> Result<(), String> {
    let question = translate::question(file, text, &tongue.name, reading, items, batch);
    let reply = ai.ask(&question)?;
    let found = translate::answers(&reply, items, batch, &ai.name());
    if found.is_empty() {
        let start: String = reply.trim().chars().take(140).collect();
        return Err(format!("“{start}”"));
    }
    project.save_words(&tongue.code, file, found, |_| true)
}

/// Flags this program is asking an AI about.
static ASKING: Mutex<Vec<(Project, u32)>> = Mutex::new(vec![]);

fn asking() -> std::sync::MutexGuard<'static, Vec<(Project, u32)>> {
    ASKING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Before the program ends: flags that still wait for its AI can be asked about again.
pub fn give_up() {
    for (project, id) in std::mem::take(&mut *asking()) {
        let _ = project.edit_flag(id, |f| {
            if f.status == Status::Working {
                f.status = Status::Draft;
            }
            Ok(())
        });
    }
}

/// Asks the AI about a flag whose status is already [`Status::Working`].
pub fn answer_flag(project: &Project, asked: &Flag, source: &str, ai: &Ai, language: &str) -> Result<(), String> {
    let question = translate::change_question(asked, source, language);
    asking().push((project.clone(), asked.id));
    let answer = ai.ask(&question).and_then(|r| translate::change_answer(&r));
    let mut all = asking();
    if let Some(i) = all.iter().position(|(p, id)| p.root == project.root && *id == asked.id) {
        all.remove(i);
    }
    drop(all);
    let failed = answer.as_ref().err().cloned();
    let saved = project.edit_flag(asked.id, |x| {
        // It may have been reopened or finished while the AI was thinking.
        if x.status != Status::Working || x.prompt != asked.prompt {
            return Ok(());
        }
        match answer {
            Ok(c) => {
                x.messages.push(Message { from: ai.name(), text: c.reply });
                x.status = if c.code.is_some() { Status::Proposed } else { Status::Answered };
                x.proposal = c.code;
            }
            Err(_) => x.status = Status::Draft,
        }
        Ok(())
    });
    failed.map_or(saved.map(drop), Err)
}

/// Puts a flag's suggestion into its file on disk. `wanted` names the one the person saw.
pub fn accept(project: &Project, id: u32, wanted: Option<&str>) -> Result<(), String> {
    online::settled(project, &AtomicBool::new(false))?.accept(id, wanted)
}

/// A sentence and how deep it is nested. `None` stands for sentences that stay the same.
pub type Row = Option<(usize, Vec<Span>)>;

/// The marked part before and after a suggestion, in plain words.
pub struct Comparison {
    pub before: Vec<Row>,
    pub after: Vec<Row>,
    pub code: String,
    /// The suggestion leaves the file unfinished or mistyped.
    pub broken: bool,
    /// Something changes that no sentence speaks of, so the code itself has to be shown.
    pub unsaid: bool,
}

/// One sentence of a part, and the code that is its own rather than that of a step inside it.
#[derive(Clone, PartialEq)]
struct Said {
    depth: usize,
    spans: Vec<Span>,
    code: String,
}

/// The sentences of a part, and the code in it that has none.
fn say(text: &str, part: Range<usize>, lang: Lang, book: &Phrasebook) -> (Vec<Said>, String) {
    let bare = |from: usize, to: usize| -> String {
        text.get(from..to).unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect()
    };
    // What is left of a range when other ranges are taken out of it.
    let rest = |of: Range<usize>, out: &mut dyn Iterator<Item = &Range<usize>>| {
        let (mut at, mut left) = (of.start, String::new());
        for r in out {
            left.push_str(&bare(at, r.start));
            at = at.max(r.end);
        }
        left + &bare(at, of.end)
    };
    let reading = reader::read(text, lang);
    let inside: Vec<_> = reading
        .flat()
        .into_iter()
        .filter(|(_, s)| s.bytes.start >= part.start && s.bytes.end <= part.end && !s.bytes.is_empty())
        .collect();
    let least = inside.iter().map(|x| x.0).min().unwrap_or(0);
    let all: Vec<Range<usize>> = inside.iter().map(|x| x.1.bytes.clone()).collect();
    let said = inside
        .iter()
        .map(|(depth, s)| Said {
            depth: depth - least,
            spans: book.say(&s.phrase),
            code: rest(s.bytes.clone(), &mut s.children.iter().map(|c| &c.bytes)),
        })
        .collect();
    (said, rest(part, &mut all.iter()))
}

/// Which sentences of each side have a partner on the other, in the same order.
fn partners(a: &[Said], b: &[Said]) -> (Vec<bool>, Vec<bool>) {
    let (mut in_a, mut in_b) = (vec![false; a.len()], vec![false; b.len()]);
    let top = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[top..].iter().rev().zip(b[top..].iter().rev()).take_while(|(x, y)| x == y).count();
    in_a[..top].fill(true);
    in_b[..top].fill(true);
    let (la, lb) = (a.len() - end, b.len() - end);
    in_a[la..].fill(true);
    in_b[lb..].fill(true);
    let (n, m) = (la - top, lb - top);
    // Very long parts that differ everywhere are simply shown whole.
    if n * m > 4_000_000 {
        return (in_a, in_b);
    }
    let mut best = vec![0u32; (n + 1) * (m + 1)];
    let at = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            best[at(i, j)] = if a[top + i] == b[top + j] {
                best[at(i + 1, j + 1)] + 1
            } else {
                best[at(i + 1, j)].max(best[at(i, j + 1)])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[top + i] == b[top + j] {
            (in_a[top + i], in_b[top + j]) = (true, true);
            (i, j) = (i + 1, j + 1);
        } else if best[at(i + 1, j)] >= best[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (in_a, in_b)
}

pub fn compare(project: &Project, flag: &Flag, source: &str, book: &Phrasebook) -> Option<Comparison> {
    let lang = Lang::from_path(Path::new(&flag.file))?;
    let placed = project.with_proposal(flag, source)?;
    let (old, old_rest) = say(source, placed.old.clone(), lang, book);
    let (new, new_rest) = say(&placed.text, placed.new.clone(), lang, book);
    let (same_old, same_new) = partners(&old, &new);
    // The same sentence for other code: the difference is one that the sentence leaves out.
    let left = |all: &[Said], same: &[bool]| -> Vec<Said> {
        all.iter().zip(same).filter(|(_, s)| !**s).map(|(x, _)| x.clone()).collect()
    };
    let (gone, come) = (left(&old, &same_old), left(&new, &same_new));
    let hidden = |x: &Said| {
        let mut twins = gone.iter().filter(|o| o.spans == x.spans).peekable();
        twins.peek().is_some() && twins.all(|o| o.code != x.code)
    };
    let changed = source[placed.old.clone()] != placed.text[placed.new.clone()];
    let unsaid = old_rest != new_rest || come.iter().any(hidden) || (changed && gone.is_empty() && come.is_empty());
    // Only what differs needs reading.
    let rows = |all: &[Said], same: &[bool]| {
        let mut out: Vec<Row> = vec![];
        for (x, same) in all.iter().zip(same) {
            if all.len() > 3 && *same {
                if out.last() != Some(&None) {
                    out.push(None);
                }
            } else {
                out.push(Some((x.depth, x.spans.clone())));
            }
        }
        out
    };
    Some(Comparison {
        before: rows(&old, &same_old),
        after: rows(&new, &same_new),
        broken: broken(&placed.text, lang) > broken(source, lang),
        unsaid,
        code: placed.text[placed.new].to_string(),
    })
}
