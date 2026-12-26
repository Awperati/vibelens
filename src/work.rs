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

/// Asks the AI about a flag whose status is already [`Status::Working`].
pub fn answer_flag(project: &Project, asked: &Flag, source: &str, ai: &Ai, language: &str) -> Result<(), String> {
    let question = translate::change_question(asked, source, language);
    let answer = ai.ask(&question).and_then(|r| translate::change_answer(&r));
    let failed = answer.as_ref().err().cloned();
    let saved = project.edit_flag(asked.id, |x| {
        // It may have been reopened or finished while the AI was thinking.
        if x.status != Status::Working {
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

/// Puts a flag's suggestion into its file on disk.
pub fn accept(project: &Project, flag: &Flag) -> Result<(), String> {
    let project = &online::settled(project, &AtomicBool::new(false))?;
    let source = project.read(&flag.file)?;
    let (place, after) = flag.locate(&source).zip(project.with_proposal(flag, &source)).ok_or("lost")?;
    let code = after[place.start..after.len() - (source.len() - place.end)].to_string();
    project.write(&flag.file, &after)?;
    project.edit_flag(flag.id, |x| {
        x.finish_with(code);
        Ok(())
    })?;
    Ok(())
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
}

pub fn compare(project: &Project, flag: &Flag, source: &str, book: &Phrasebook) -> Option<Comparison> {
    let lang = Lang::from_path(Path::new(&flag.file))?;
    let at = flag.locate(source)?;
    let after = project.with_proposal(flag, source)?;
    let end = after.len() - (source.len() - at.end);
    let say = |text: &str, part: Range<usize>| -> Vec<(usize, Vec<Span>)> {
        let reading = reader::read(text, lang);
        let inside: Vec<_> = reading
            .flat()
            .into_iter()
            .filter(|(_, s)| s.bytes.start >= part.start && s.bytes.end <= part.end && !s.bytes.is_empty())
            .map(|(d, s)| (d, book.say(&s.phrase)))
            .collect();
        let least = inside.iter().map(|x| x.0).min().unwrap_or(0);
        inside.into_iter().map(|(d, s)| (d - least, s)).collect()
    };
    let old = say(source, at.clone());
    let new = say(&after, at.start..end);
    // Only what differs needs reading.
    let rows = |mine: &[(usize, Vec<Span>)], other: &[(usize, Vec<Span>)]| {
        let mut out: Vec<Row> = vec![];
        for row in mine {
            if mine.len() > 3 && other.iter().any(|(_, o)| *o == row.1) {
                if out.last() != Some(&None) {
                    out.push(None);
                }
            } else {
                out.push(Some(row.clone()));
            }
        }
        out
    };
    Some(Comparison {
        before: rows(&old, &new),
        after: rows(&new, &old),
        code: after[at.start..end].to_string(),
        broken: broken(&after, lang) > broken(source, lang),
    })
}
