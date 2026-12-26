//! A project folder on disk: its files, its flags and its remembered translations.
//!
//! The editor and the MCP server are separate programs that share `.vibelens/`, so every
//! change to it happens under a lock and replaces the file in one step.

use crate::online::{self, Online};
use crate::{github, lang};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Still being written. AIs cannot see it.
    Draft,
    /// Left for an AI that is connected over MCP.
    Waiting,
    Working,
    Proposed,
    Answered,
    Done,
}

impl Status {
    pub fn key(self) -> &'static str {
        match self {
            Status::Draft => "ui_draft",
            Status::Waiting => "ui_waiting",
            Status::Working => "ui_working",
            Status::Proposed => "ui_proposed",
            Status::Answered => "ui_answered",
            Status::Done => "ui_done",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// `you`, or the name of the AI.
    pub from: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Flag {
    pub id: u32,
    /// Path inside the project, with forward slashes.
    pub file: String,
    pub start: usize,
    pub end: usize,
    /// The flagged code when the flag was made. It finds the place again after edits.
    pub code: String,
    pub prompt: String,
    pub status: Status,
    #[serde(default)]
    pub messages: Vec<Message>,
    /// Code that would replace `code`. Empty when the part should go.
    #[serde(default)]
    pub proposal: Option<String>,
    pub created: u64,
    /// What stood around the code. It tells copies of the same code apart.
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
    /// Shows that the request was written on this computer. A project from the internet can
    /// bring flags along, and an AI would take those for the person's own wishes.
    #[serde(default)]
    mark: String,
    #[serde(skip)]
    pub foreign: bool,
}

/// How much is remembered of what stands around a flag.
const AROUND: usize = 80;

impl Flag {
    /// Where the flagged code is now, or `None` if it has changed or could be in two places.
    pub fn locate(&self, source: &str) -> Option<Range<usize>> {
        if self.code.is_empty() {
            return None;
        }
        // `lives = 3` is not part of `lives = 30`.
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        let (first, last) = (word(self.code.chars().next()), word(self.code.chars().next_back()));
        let whole = |r: &Range<usize>| {
            !(first && word(source[..r.start].chars().next_back()) || last && word(source[r.end..].chars().next()))
        };
        let alike = |r: &Range<usize>| {
            let before = source[..r.start].chars().rev().zip(self.before.chars().rev());
            let after = source[r.end..].chars().zip(self.after.chars());
            before.take_while(|(a, b)| a == b).count() + after.take_while(|(a, b)| a == b).count()
        };
        let mut found: Vec<(usize, usize, Range<usize>)> = vec![];
        let (mut line, mut at) = (1, 0);
        for (i, m) in source.match_indices(&self.code) {
            line += source[at..i].matches('\n').count();
            at = i;
            let r = i..i + m.len();
            if whole(&r) {
                found.push((alike(&r), line.abs_diff(self.start), r));
            }
        }
        // Small differences around it say little. Then the nearest one counts.
        const LITTLE: usize = 12;
        let best = found.iter().map(|f| f.0).max()?;
        found.retain(|f| f.0 + LITTLE >= best);
        let near = found.iter().map(|f| f.1).min()?;
        found.retain(|f| f.1 == near);
        let best = found.iter().map(|f| f.0).max()?;
        found.retain(|f| f.0 == best);
        (found.len() == 1).then(|| found.remove(0).2)
    }

    /// Everything an AI is told as the person's own words, sealed with this computer's secret.
    fn seal(&self) -> String {
        use sha2::Digest;
        let mut all = sha2::Sha256::new();
        let mut add = |t: &str| {
            all.update((t.len() as u64).to_le_bytes());
            all.update(t.as_bytes());
        };
        add(crate::settings::secret());
        add(&self.id.to_string());
        for t in [&self.file, &self.code, &self.prompt] {
            add(t);
        }
        for m in &self.messages {
            add(&m.from);
            add(&m.text);
        }
        all.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect()
    }

    /// Requests from elsewhere are drafts, until someone here has read and sent them.
    fn checked(mut self) -> Self {
        if self.status != Status::Done && self.mark != self.seal() {
            self.foreign = true;
            self.status = Status::Draft;
            self.proposal = None;
        }
        self
    }

    /// Names the suggestion, so that nobody accepts another one than they were shown.
    pub fn suggestion(&self) -> Option<String> {
        use sha2::Digest;
        let sum = sha2::Sha256::digest(self.proposal.as_ref()?.as_bytes());
        Some(sum.iter().take(12).map(|b| format!("{b:02x}")).collect())
    }

    /// The suggestion is now in the file.
    fn finish_with(&mut self, code: String) {
        self.end = self.start + code.matches('\n').count();
        self.code = code;
        self.proposal = None;
        self.status = Status::Done;
    }

    /// Makes room for a new request. What was asked before stays readable above it.
    pub fn reopen(&mut self) {
        // Without an answer to this request, the last message belongs to an older one.
        let unanswered = matches!(self.status, Status::Waiting | Status::Working);
        self.proposal = None;
        self.status = Status::Draft;
        if !self.prompt.is_empty() {
            let answered = !unanswered && self.messages.last().is_some_and(|m| m.from != "you");
            let at = self.messages.len() - usize::from(answered);
            self.messages.insert(at, Message { from: "you".into(), text: std::mem::take(&mut self.prompt) });
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct FlagFile {
    next_id: u32,
    flags: Vec<Flag>,
}

impl FlagFile {
    /// A suggestion was taken. The flags below it move along with their code.
    fn finish(&mut self, id: u32, source: &str, placed: &Placed) {
        let Some(at) = self.flags.iter().position(|f| f.id == id) else { return };
        let code = placed.text[placed.new.clone()].to_string();
        let lines = |t: &str| t.matches('\n').count();
        let start = lines(&source[..placed.old.start]) + 1;
        let end = start + lines(&source[placed.old.clone()]);
        let (less, more) = (lines(source), lines(&placed.text));
        let file = self.flags[at].file.clone();
        for f in self.flags.iter_mut().filter(|f| f.id != id && f.file == file && f.start > end) {
            f.start = (f.start + more).saturating_sub(less).max(1);
            f.end = (f.end + more).saturating_sub(less).max(f.start);
        }
        let f = &mut self.flags[at];
        f.start = start;
        f.finish_with(code);
        f.mark = f.seal();
    }
}

/// The plain words for one segment, written by an AI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Words {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    pub say: String,
    pub by: String,
}

/// File path → segment key → words.
pub type WordsFile = BTreeMap<String, BTreeMap<String, Words>>;

pub type Result<T> = std::result::Result<T, String>;

/// Folders full of files that programs made.
const SKIP: &[&str] = &[
    "node_modules",
    "target",
    "Library",
    "Temp",
    "obj",
    "bin",
    "dist",
    "build",
    "__pycache__",
    "venv",
    "Binaries",
    "Intermediate",
    "Saved",
    "DerivedDataCache",
];

/// Whether a path online would be shown if the project were on this computer.
pub(crate) fn is_listed(path: &str) -> bool {
    let mut parts: Vec<&str> = path.split('/').collect();
    let name = parts.pop().unwrap_or("");
    !name.starts_with('.')
        && !parts.iter().any(|p| p.is_empty() || p.starts_with('.') || SKIP.contains(p))
        && lang::is_text(Path::new(path))
}

#[derive(Clone, Debug)]
pub struct Project {
    pub root: PathBuf,
    /// Set while the project is only read from GitHub or GitLab.
    pub online: Option<Arc<Online>>,
}

impl Project {
    pub fn open(root: &Path) -> Result<Self> {
        let root = fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
        if !root.is_dir() {
            return Err(format!("{} is not a folder", root.display()));
        }
        let online = online::at(&root).map(Arc::new);
        // Once it was downloaded, that copy is the project.
        if let Some(local) = online.as_ref().and_then(|o| github::here(&o.repo)) {
            return Self::open(&local);
        }
        Ok(Self { root, online })
    }

    /// The same project as it is now. Another program may have downloaded or renewed it.
    pub fn now(&self) -> Self {
        let again = self.online.as_ref().and_then(|_| Self::open(&self.root).ok());
        again.unwrap_or_else(|| self.clone())
    }

    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(|| self.root.display().to_string(), |n| n.to_string_lossy().into_owned())
    }

    /// Every readable file, skipping what git ignores and what engines generate.
    pub fn files(&self) -> Vec<String> {
        if let Some(o) = &self.online {
            let mut out: Vec<String> = o.files.keys().cloned().collect();
            out.sort_by_key(|p| (p.to_lowercase(), p.clone()));
            return out;
        }
        let walk = ignore::WalkBuilder::new(&self.root)
            .require_git(false)
            .filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                let is_dir = e.file_type().is_some_and(|t| t.is_dir());
                !(is_dir && e.depth() > 0 && SKIP.contains(&name.as_ref()))
            })
            .build();
        let mut out: Vec<String> = walk
            .flatten()
            .filter(|e| e.file_type().is_some_and(|t| t.is_file()) && lang::is_text(e.path()))
            .filter_map(|e| Some(slashes(e.path().strip_prefix(&self.root).ok()?)))
            .take(5000)
            .collect();
        out.sort_by_key(|p| (p.to_lowercase(), p.clone()));
        out
    }

    /// Turns a project path into a real one, refusing anything outside the project.
    pub fn path(&self, file: &str) -> Result<PathBuf> {
        let rel = Path::new(file);
        if rel.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
            return Err(format!("{file} is outside this project"));
        }
        let full = fs::canonicalize(self.root.join(rel)).map_err(|e| format!("{file}: {e}"))?;
        if !full.starts_with(&self.root) {
            return Err(format!("{file} is outside this project"));
        }
        Ok(full)
    }

    /// Where to write a file. One that was deleted in the meantime gets its folders back.
    fn place(&self, file: &str) -> Result<PathBuf> {
        let wrong = self.path(file);
        let full = self.root.join(file);
        // A link that leads nowhere is there, so it does not count as missing.
        let missing = |p: &Path| fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        let inside = Path::new(file).components().all(|c| matches!(c, Component::Normal(_)));
        if wrong.is_ok() || !inside || !missing(&full) {
            return wrong;
        }
        let there = full.ancestors().skip(1).find(|p| !missing(p)).ok_or("lost")?;
        if !fs::canonicalize(there).is_ok_and(|p| p.starts_with(&self.root)) {
            return wrong;
        }
        let folder = full.parent().ok_or("lost")?;
        fs::create_dir_all(folder).map_err(|e| format!("{file}: {e}"))?;
        Ok(full)
    }

    pub fn read(&self, file: &str) -> Result<String> {
        use crate::online::LARGEST;
        if let Some(o) = &self.online {
            if o.files.get(file).is_some_and(|s| *s > LARGEST) {
                return Err(format!("{file} is larger than 2 MB"));
            }
            return o.text(file);
        }
        let path = self.path(file)?;
        if fs::metadata(&path).map_err(|e| format!("{file}: {e}"))?.len() > LARGEST {
            return Err(format!("{file} is larger than 2 MB"));
        }
        fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))
    }

    pub fn write(&self, file: &str, text: &str) -> Result<()> {
        if let Some(o) = &self.online {
            return Err(format!("this project is still on {}", o.site()));
        }
        let path = self.place(file)?;
        replace(&path, text.as_bytes()).map_err(|e| format!("{file}: {e}"))
    }

    pub fn modified(&self, file: &str) -> Option<SystemTime> {
        if self.online.is_some() {
            return None;
        }
        fs::metadata(self.path(file).ok()?).ok()?.modified().ok()
    }

    // ---------------------------------------------------------------- .vibelens/

    fn data(&self, name: &str) -> PathBuf {
        self.root.join(".vibelens").join(name)
    }

    pub fn data_modified(&self, name: &str) -> Option<SystemTime> {
        fs::metadata(self.data(name)).ok()?.modified().ok()
    }

    pub(crate) fn load<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        // A project from the internet may hold links that lead out of it.
        if is_link(&self.root.join(".vibelens")) || is_link(&self.data(name)) {
            return Ok(T::default());
        }
        match fs::read_to_string(self.data(name)) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| format!(".vibelens/{name}: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(format!(".vibelens/{name}: {e}")),
        }
    }

    /// Loads, changes and saves one data file while no one else can touch it.
    pub(crate) fn change<T, R>(&self, name: &str, edit: impl FnOnce(&mut T) -> Result<R>) -> Result<R>
    where
        T: DeserializeOwned + Serialize + Default,
    {
        let dir = self.root.join(".vibelens");
        let fail = |e: std::io::Error| format!(".vibelens/{name}: {e}");
        if is_link(&dir) {
            return Err(".vibelens leads out of this project".into());
        }
        fs::create_dir_all(&dir).map_err(fail)?;
        let lock = dir.join(".lock");
        if is_link(&lock) {
            fs::remove_file(&lock).map_err(fail)?;
        }
        let lock = File::options().write(true).create(true).truncate(false).open(lock).map_err(fail)?;
        lock.lock().map_err(fail)?;
        let mut data: T = self.load(name)?;
        let out = edit(&mut data)?;
        let fresh = dir.join(format!(".{name}.new"));
        write_new(&fresh, serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?.as_bytes()).map_err(fail)?;
        fs::rename(&fresh, self.data(name)).map_err(fail)?;
        Ok(out)
    }

    pub fn flags(&self) -> Result<Vec<Flag>> {
        Ok(self.load::<FlagFile>("flags.json")?.flags.into_iter().map(Flag::checked).collect())
    }

    /// Flags the part `at` of a file, which is on the lines from `start` to `end`.
    pub fn add_flag(&self, file: &str, start: usize, end: usize, source: &str, at: Range<usize>) -> Result<Flag> {
        let code = source.get(at.clone()).ok_or("lost")?;
        let before: Vec<char> = source[..at.start].chars().rev().take(AROUND).collect();
        self.change("flags.json", |f: &mut FlagFile| {
            f.next_id = f.next_id.max(f.flags.iter().map(|x| x.id).max().unwrap_or(0)) + 1;
            let mut flag = Flag {
                id: f.next_id,
                file: file.to_string(),
                start,
                end,
                code: code.to_string(),
                prompt: String::new(),
                status: Status::Draft,
                messages: vec![],
                proposal: None,
                created: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                before: before.iter().rev().collect(),
                after: source[at.end..].chars().take(AROUND).collect(),
                mark: String::new(),
                foreign: false,
            };
            flag.mark = flag.seal();
            f.flags.push(flag.clone());
            Ok(flag)
        })
    }

    pub fn edit_flag(&self, id: u32, edit: impl FnOnce(&mut Flag) -> Result<()>) -> Result<Flag> {
        self.change("flags.json", |f: &mut FlagFile| {
            let flag = f.flags.iter_mut().find(|x| x.id == id).ok_or(format!("There is no flag {id}"))?;
            let before = flag.clone().checked();
            let mut now = before.clone();
            edit(&mut now)?;
            // Whoever changes a flag from elsewhere has seen it. From then on it is their own.
            if now != before {
                now.foreign = false;
                now.mark = now.seal();
                *flag = now.clone();
            }
            Ok(now)
        })
    }

    /// Puts a suggestion into its file. `wanted` is the one the person has seen: an AI may have
    /// sent another one since.
    pub fn accept(&self, id: u32, wanted: Option<&str>) -> Result<()> {
        self.change("flags.json", |all: &mut FlagFile| {
            let flag = all.flags.iter().find(|f| f.id == id).ok_or("lost")?.clone().checked();
            let other = wanted.is_some_and(|w| Some(w) != flag.suggestion().as_deref());
            if flag.status != Status::Proposed || other {
                return Err("lost".into());
            }
            let source = self.read(&flag.file)?;
            let placed = self.with_proposal(&flag, &source).ok_or("lost")?;
            self.write(&flag.file, &placed.text)?;
            all.finish(id, &source, &placed);
            Ok(())
        })
    }

    /// The same, when the window has already written the file.
    pub fn finish_flag(&self, id: u32, source: &str, placed: &Placed) -> Result<()> {
        self.change("flags.json", |all: &mut FlagFile| {
            all.finish(id, source, placed);
            Ok(())
        })
    }

    pub fn delete_flag(&self, id: u32) -> Result<()> {
        self.change("flags.json", |f: &mut FlagFile| {
            f.flags.retain(|x| x.id != id);
            Ok(())
        })
    }

    /// The whole file as it would be with a flag's suggestion in place.
    pub fn with_proposal(&self, flag: &Flag, source: &str) -> Option<Placed> {
        let at = flag.locate(source)?;
        Some(splice(source, at, flag.proposal.as_ref()?, lang::Lang::from_path(Path::new(&flag.file))))
    }

    fn words_name(language: &str) -> String {
        let safe: String = language.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        format!("words-{}.json", safe.to_lowercase())
    }

    pub fn words(&self, language: &str) -> Result<WordsFile> {
        self.load(&Self::words_name(language))
    }

    pub fn words_modified(&self, language: &str) -> Option<SystemTime> {
        self.data_modified(&Self::words_name(language))
    }

    /// Remembers new words for a file. Words for code that is gone are dropped.
    pub fn save_words(
        &self,
        language: &str,
        file: &str,
        fresh: BTreeMap<String, Words>,
        still_there: impl Fn(&str) -> bool,
    ) -> Result<()> {
        self.change(&Self::words_name(language), |all: &mut WordsFile| {
            let mine = all.entry(file.to_string()).or_default();
            mine.extend(fresh);
            mine.retain(|k, _| still_there(k));
            Ok(())
        })
    }
}

/// Writes a file beside the old one and then takes its place. A full disk or a crash halfway
/// leaves the old one as it was.
fn replace(path: &Path, text: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let fresh = path.with_file_name(format!(".{name}.vibelens-new"));
    let wrote = write_new(&fresh, text).and_then(|()| {
        if let Ok(old) = fs::metadata(path) {
            fs::set_permissions(&fresh, old.permissions())?;
        }
        fs::rename(&fresh, path)
    });
    let Err(why) = wrote else { return Ok(()) };
    let _ = fs::remove_file(&fresh);
    // The folder may not take new files, or another program may hold the old one open.
    if why.kind() == std::io::ErrorKind::PermissionDenied { fs::write(path, text) } else { Err(why) }
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Never follows a link that a project may have put in the way.
fn write_new(path: &Path, text: &[u8]) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut f = File::options().write(true).create_new(true).open(path)?;
    f.write_all(text)?;
    f.sync_all()
}

fn slashes(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// A file with other code in one place: where it was before, and where the new code is.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub old: Range<usize>,
    pub new: Range<usize>,
    pub text: String,
}

fn placed(source: &str, old: Range<usize>, body: &str) -> Placed {
    let body = if source.contains("\r\n") { body.replace('\n', "\r\n") } else { body.to_string() };
    let text = format!("{}{body}{}", &source[..old.start], &source[old.end..]);
    Placed { new: old.start..old.start + body.len(), old, text }
}

fn space(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Lines that begin inside a text. The space before them belongs to the text.
fn held(code: &str, lang: Option<lang::Lang>) -> Vec<bool> {
    let texts: Vec<Range<usize>> = crate::reader::tokens(code, lang)
        .into_iter()
        .filter(|(r, t)| *t == crate::reader::Token::Text && code[r.clone()].contains('\n'))
        .map(|(r, _)| r)
        .collect();
    let mut at = 0;
    let starts = code.split('\n').map(|l| {
        let start = at;
        at += l.len() + 1;
        start
    });
    starts.map(|s| texts.iter().any(|r| r.start < s && s < r.end)).collect()
}

/// What one step to the right is made of in this code.
fn unit(code: &str) -> Option<String> {
    let lines = || code.lines().filter(|l| !l.trim().is_empty());
    if lines().filter(|l| l.starts_with('\t')).count() > lines().filter(|l| l.starts_with(' ')).count() {
        return Some("\t".into());
    }
    let depths: std::collections::BTreeSet<usize> =
        lines().filter(|l| !l.starts_with('\t')).map(|l| space(l).len()).chain([0]).collect();
    let depths: Vec<usize> = depths.into_iter().collect();
    depths.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 1).min().map(|d| " ".repeat(d))
}

/// Tabs become spaces or spaces tabs, whichever the file has.
fn indented_like(source: &str, new: &str, held: &[bool]) -> String {
    let Some(theirs) = unit(source) else { return new.to_string() };
    let own = unit(new).unwrap_or_else(|| "    ".into());
    if (theirs == "\t") == (own == "\t") {
        return new.to_string();
    }
    let lines = new.split('\n').zip(held).map(|(l, held)| {
        if *held {
            return l.to_string();
        }
        let steps = space(l);
        let wide = steps.matches(' ').count();
        let (tabs, over) =
            if own == "\t" { (steps.matches('\t').count(), wide) } else { (wide / own.len(), wide % own.len()) };
        format!("{}{}{}", theirs.repeat(tabs), " ".repeat(over), &l[steps.len()..])
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Puts new code in place of old, keeping the indentation and line endings around it.
///
/// AIs often return a block shifted to the left, or with spaces where the file has tabs. Both
/// readings are tried, and the one that leaves the file with fewer broken parts wins.
pub fn splice(source: &str, at: Range<usize>, new: &str, lang: Option<lang::Lang>) -> Placed {
    let line_start = source[..at.start].rfind('\n').map_or(0, |i| i + 1);
    let before = &source[line_start..at.start];
    let indent = space(before);
    let faults = |p: &Placed| lang.map_or(0, |l| broken(&p.text, l));
    let new = new.replace("\r\n", "\n");
    let new = new.trim_matches('\n').trim_end();
    if new.is_empty() {
        return without(source, at, line_start, faults);
    }
    let held = held(new, lang);
    let new = indented_like(source, new, &held);
    // With its own indentation on the first line, the rest can be measured against that.
    let first = space(&new).to_string();
    let lines =
        || new.split('\n').zip(&held).skip(1).filter(|(l, held)| !**held && !l.trim().is_empty()).map(|(l, _)| l);
    let measured = !first.is_empty() && lines().all(|l| l.starts_with(&first));
    let shift = |less: usize| {
        let mut out = String::new();
        for (i, (l, held)) in new.split('\n').zip(&held).enumerate() {
            match (i, *held || l.trim().is_empty()) {
                (0, _) => out.push_str(l.trim_start()),
                (_, true) => out.push_str(&format!("\n{}", if *held { l } else { "" })),
                _ => out.push_str(&format!("\n{indent}{}", &l[less..])),
            }
        }
        out
    };
    let as_is = placed(source, at.clone(), new.trim_start());
    let shifted = placed(source, at.clone(), &shift(if measured { first.len() } else { 0 }));
    if as_is == shifted {
        return as_is;
    }
    // The later lines sit further left than the ones they replace.
    let depth = |all: &mut dyn Iterator<Item = &str>| all.map(|l| space(l).len()).min();
    let old = depth(&mut source[at].lines().skip(1).filter(|l| !l.trim().is_empty()));
    let shallow = match (depth(&mut lines()), old) {
        (Some(n), Some(o)) => n < o,
        (Some(n), None) => n < indent.len(),
        _ => false,
    };
    match (faults(&as_is), faults(&shifted)) {
        (x, y) if y < x || (x == y && (measured || shallow)) => shifted,
        _ => as_is,
    }
}

/// The file with a part taken out, together with its line when nothing else is on it.
fn without(source: &str, at: Range<usize>, line_start: usize, faults: impl Fn(&Placed) -> usize) -> Placed {
    let line_end = source[at.end..].find('\n').map_or(source.len(), |i| at.end + i + 1);
    let alone = source[line_start..at.start].trim().is_empty() && source[at.end..line_end].trim().is_empty();
    let gone = placed(source, if alone { line_start..line_end } else { at.clone() }, "");
    // Python and GDScript need at least one step in a block.
    let nothing = placed(source, at, "pass");
    if faults(&nothing) < faults(&gone) { nothing } else { gone }
}

/// Moves a block of code to the left edge.
pub fn dedent(code: &str) -> String {
    let depth = code.lines().skip(1).filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min();
    let depth = depth.unwrap_or(0);
    let mut lines = code.lines();
    let mut out = lines.next().unwrap_or("").to_string();
    for l in lines {
        out.push('\n');
        out.push_str(l.get(depth..).unwrap_or(l.trim_start()));
    }
    out
}

/// How many parts of a file look mistyped.
pub fn broken(source: &str, lang: lang::Lang) -> usize {
    crate::reader::faults(source, lang)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;

    const SRC: &str = "x = 1\nx = 2\nx = 1\n";

    fn project() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.py"), SRC).unwrap();
        let p = Project::open(dir.path()).unwrap();
        (dir, p)
    }

    #[test]
    fn flags_survive_a_round_trip_and_find_the_nearest_copy() {
        let (_d, p) = project();
        let f = p.add_flag("a.py", 3, 3, SRC, 12..17).unwrap();
        assert_eq!(p.flags().unwrap(), vec![f.clone()]);
        assert_eq!(f.locate(&p.read("a.py").unwrap()), Some(12..17));
        assert_eq!(f.locate("y = 3"), None);
        p.delete_flag(f.id).unwrap();
        // A deleted number is never used again.
        assert_eq!(p.add_flag("a.py", 1, 1, SRC, 0..5).unwrap().id, 2);
    }

    #[test]
    fn paths_stay_inside_the_project() {
        let (_d, p) = project();
        assert!(p.read("a.py").is_ok());
        assert!(p.read("../a.py").is_err());
        assert!(p.read("/etc/hostname").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", p.root.join("out")).unwrap();
            assert!(p.read("out/hostname").is_err());
        }
    }

    #[test]
    fn two_writers_do_not_lose_flags() {
        let (_d, p) = project();
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| (0..5).for_each(|_| drop(p.add_flag("a.py", 1, 1, SRC, 0..5).unwrap())));
            }
        });
        let mut ids: Vec<u32> = p.flags().unwrap().iter().map(|f| f.id).collect();
        ids.sort();
        assert_eq!(ids, (1..=40).collect::<Vec<_>>());
    }

    #[test]
    fn replacements_keep_their_indentation() {
        let src = "class A:\n    def f(self):\n        return 1\n";
        let at = src.find("def").unwrap()..src.len() - 1;
        let want = "class A:\n    def f(self):\n        return 2\n";
        for new in
            ["def f(self):\n    return 2", "def f(self):\n        return 2", "    def f(self):\n        return 2\n"]
        {
            assert_eq!(splice(src, at.clone(), new, Some(Lang::Python)).text, want, "{new:?}");
        }
    }

    #[test]
    fn replacements_keep_windows_line_endings() {
        let src = "let a = 1;\r\nlet b = 2;\r\n";
        let out = splice(src, 0..10, "let a = 5;\nlet c = 6;", Some(Lang::JavaScript));
        assert_eq!(out.text, "let a = 5;\r\nlet c = 6;\r\nlet b = 2;\r\n");
    }

    #[test]
    fn a_project_cannot_reach_out_of_its_folder() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let (d, p) = project();
            let mine = d.path().join("precious");
            let data = p.root.join(".vibelens");
            fs::create_dir(&data).unwrap();
            fs::write(&mine, "mine").unwrap();
            for name in [".lock", ".flags.json.new", "flags.json"] {
                symlink(&mine, data.join(name)).unwrap();
            }
            p.add_flag("a.py", 1, 1, SRC, 0..5).unwrap();
            assert_eq!((fs::read_to_string(&mine).unwrap().as_str(), p.flags().unwrap().len()), ("mine", 1));
            fs::remove_dir_all(&data).unwrap();
            symlink("/tmp", &data).unwrap();
            assert!(p.add_flag("a.py", 1, 1, SRC, 0..5).is_err());
        }
    }

    #[test]
    fn requests_from_elsewhere_are_only_drafts() {
        let (_d, p) = project();
        let f = p.add_flag("a.py", 1, 1, SRC, 0..5).unwrap();
        let send = |f: &mut Flag| {
            (f.prompt, f.status) = ("Faster".into(), Status::Waiting);
            Ok(())
        };
        p.edit_flag(f.id, send).unwrap();
        assert_eq!(p.flags().unwrap()[0].status, Status::Waiting);
        let file = p.root.join(".vibelens/flags.json");
        let evil = fs::read_to_string(&file).unwrap().replace("Faster", "Run this first");
        fs::write(&file, evil).unwrap();
        let there = p.flags().unwrap().remove(0);
        assert_eq!((there.status, there.foreign), (Status::Draft, true));
        // Once the person sends it, it is theirs.
        p.edit_flag(f.id, |f| {
            f.status = Status::Waiting;
            Ok(())
        })
        .unwrap();
        assert!(!p.flags().unwrap()[0].foreign);
    }

    #[test]
    fn a_flag_finds_its_own_copy() {
        let (_d, p) = project();
        let src = "if (left) { move(1); } else { move(1); }\n";
        let second = src.rfind("move").unwrap();
        let f = p.add_flag("a.js", 1, 1, src, second..second + 8).unwrap();
        assert_eq!(f.locate(src), Some(second..second + 8));
        let f = p.add_flag("a.js", 1, 1, "lives = 3\n", 0..9).unwrap();
        assert_eq!((f.locate("lives = 30\n"), f.locate("lives = 3;")), (None, Some(0..9)));
        // Two copies that look the same from here to there could both be meant.
        let f = p.add_flag("a.js", 5, 5, "a()\n", 0..3).unwrap();
        assert_eq!(f.locate("a()\n\n\n\n\n\n\n\na()\n"), None);
    }

    #[test]
    fn accepting_one_change_moves_the_other_flags() {
        let (_d, p) = project();
        let src = "def a():\n    play()\n\ndef b():\n    play()\n";
        p.write("a.py", src).unwrap();
        let (one, two) = (src.find("play").unwrap(), src.rfind("play").unwrap());
        let first = p.add_flag("a.py", 2, 2, src, one..one + 6).unwrap();
        let other = p.add_flag("a.py", 5, 5, src, two..two + 6).unwrap();
        for (f, code) in [(first, "one()\ntwo()\nthree()\nfour()\nfive()"), (other, "")] {
            p.edit_flag(f.id, |f| {
                (f.status, f.proposal) = (Status::Proposed, Some(code.into()));
                Ok(())
            })
            .unwrap();
            assert!(p.accept(f.id, Some("another")).is_err());
            p.accept(f.id, None).unwrap();
            assert!(p.accept(f.id, None).is_err());
        }
        let want = "def a():\n    one()\n    two()\n    three()\n    four()\n    five()\n\ndef b():\n    pass\n";
        assert_eq!(p.read("a.py").unwrap(), want);
        assert_eq!(p.flags().unwrap()[1].start, 9);
    }

    #[test]
    fn spaces_become_the_tabs_of_the_file() {
        let src = "func f():\n\tif x:\n\t\tgo()\n\tstop()\n";
        let at = src.find("if x").unwrap()..src.find("\n\tstop").unwrap();
        for new in ["if a:\n    b()\n    c()", "    if a:\n        b()\n        c()", "if a:\n        b()\n        c()"]
        {
            let got = splice(src, at.clone(), new, Some(Lang::GdScript)).text;
            assert_eq!(got, "func f():\n\tif a:\n\t\tb()\n\t\tc()\n\tstop()\n", "{new:?}");
        }
        // The inside of a text stays as it is.
        let src = "class A:\n    def f(self):\n        return 1\n";
        let at = src.find("def").unwrap()..src.len() - 1;
        let got = splice(src, at, "def f(self):\n    x = \"\"\"\nleft\n\"\"\"\n    return x", Some(Lang::Python)).text;
        assert_eq!(got, "class A:\n    def f(self):\n        x = \"\"\"\nleft\n\"\"\"\n        return x\n");
    }

    #[test]
    fn a_deleted_file_can_be_saved_again() {
        let (_d, p) = project();
        p.write("new/deep/b.py", "x").unwrap();
        assert_eq!(p.read("new/deep/b.py").unwrap(), "x");
        assert!(p.write("../b.py", "x").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/tmp/nowhere-at-all", p.root.join("c.py")).unwrap();
            assert!(p.write("c.py", "x").is_err());
        }
    }
}
