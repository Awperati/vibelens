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
    /// Code that would replace `code`.
    #[serde(default)]
    pub proposal: Option<String>,
    pub created: u64,
}

impl Flag {
    /// Where the flagged code is now, or `None` if it has changed.
    pub fn locate(&self, source: &str) -> Option<Range<usize>> {
        if self.code.is_empty() {
            return None;
        }
        let line_at = |byte: usize| source[..byte].matches('\n').count() + 1;
        source
            .match_indices(&self.code)
            .map(|(i, m)| i..i + m.len())
            .min_by_key(|r| line_at(r.start).abs_diff(self.start))
    }

    /// The suggestion is now in the file.
    pub fn finish_with(&mut self, code: String) {
        self.end = self.start + code.matches('\n').count();
        self.code = code;
        self.proposal = None;
        self.status = Status::Done;
    }

    /// Makes room for a new request. What was asked before stays readable above it.
    pub fn reopen(&mut self) {
        self.proposal = None;
        self.status = Status::Draft;
        if !self.prompt.is_empty() {
            let at = self.messages.len().saturating_sub(1);
            self.messages.insert(at, Message { from: "you".into(), text: std::mem::take(&mut self.prompt) });
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct FlagFile {
    next_id: u32,
    flags: Vec<Flag>,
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

/// Whether a path on GitHub would be shown if the project were on this computer.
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
    /// Set while the project is only read from GitHub.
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

    pub fn read(&self, file: &str) -> Result<String> {
        const LARGEST: u64 = 2_000_000;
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
        if self.online.is_some() {
            return Err("this project is still on GitHub".into());
        }
        fs::write(self.path(file)?, text).map_err(|e| format!("{file}: {e}"))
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
        fs::create_dir_all(&dir).map_err(fail)?;
        let lock = File::create(dir.join(".lock")).map_err(fail)?;
        lock.lock().map_err(fail)?;
        let mut data: T = self.load(name)?;
        let out = edit(&mut data)?;
        let fresh = dir.join(format!(".{name}.new"));
        let mut f = File::create(&fresh).map_err(fail)?;
        f.write_all(serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?.as_bytes()).map_err(fail)?;
        f.sync_all().map_err(fail)?;
        fs::rename(&fresh, self.data(name)).map_err(fail)?;
        Ok(out)
    }

    pub fn flags(&self) -> Result<Vec<Flag>> {
        self.load::<FlagFile>("flags.json").map(|f| f.flags)
    }

    pub fn add_flag(&self, file: &str, start: usize, end: usize, code: &str) -> Result<Flag> {
        self.change("flags.json", |f: &mut FlagFile| {
            f.next_id = f.next_id.max(f.flags.iter().map(|x| x.id).max().unwrap_or(0)) + 1;
            let flag = Flag {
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
            };
            f.flags.push(flag.clone());
            Ok(flag)
        })
    }

    pub fn edit_flag(&self, id: u32, edit: impl FnOnce(&mut Flag) -> Result<()>) -> Result<Flag> {
        self.change("flags.json", |f: &mut FlagFile| {
            let flag = f.flags.iter_mut().find(|x| x.id == id).ok_or(format!("There is no flag {id}"))?;
            edit(flag)?;
            Ok(flag.clone())
        })
    }

    pub fn delete_flag(&self, id: u32) -> Result<()> {
        self.change("flags.json", |f: &mut FlagFile| {
            f.flags.retain(|x| x.id != id);
            Ok(())
        })
    }

    /// The whole file as it would be with a flag's suggestion in place.
    pub fn with_proposal(&self, flag: &Flag, source: &str) -> Option<String> {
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

fn slashes(p: &Path) -> String {
    p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Puts new code in place of old, keeping the indentation and line endings around it.
///
/// AIs often return a block shifted to the left. Both readings are tried, and the one that
/// leaves the file with fewer broken parts wins.
pub fn splice(source: &str, at: Range<usize>, new: &str, lang: Option<lang::Lang>) -> String {
    let line_start = source[..at.start].rfind('\n').map_or(0, |i| i + 1);
    let before = &source[line_start..at.start];
    let indent: String = before.chars().take_while(|c| c.is_whitespace()).collect();
    let new = new.replace("\r\n", "\n");
    let new = new.trim_matches('\n').trim_end();
    let as_is = new.trim_start().to_string();
    let shifted = {
        let mut lines = new.lines();
        let mut out = lines.next().unwrap_or("").trim_start().to_string();
        for l in lines {
            out.push('\n');
            if !l.trim().is_empty() {
                out.push_str(&indent);
                out.push_str(l);
            }
        }
        out
    };
    let build = |body: &str| {
        let body = if source.contains("\r\n") { body.replace('\n', "\r\n") } else { body.to_string() };
        format!("{}{}{}", &source[..at.start], body, &source[at.end..])
    };
    let (a, b) = (build(&as_is), build(&shifted));
    if indent.is_empty() || a == b {
        return a;
    }
    let Some(lang) = lang else { return a };
    // The later lines sit further left than the ones they replace.
    let depth =
        |t: &str| t.lines().skip(1).filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min();
    let shallow = match (depth(new), depth(&source[at.clone()])) {
        (Some(n), Some(o)) => n < o,
        (Some(n), None) => n < indent.len(),
        _ => false,
    };
    match (broken(&a, lang), broken(&b, lang)) {
        (x, y) if y < x || (x == y && shallow) => b,
        _ => a,
    }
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

    fn project() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.py"), "x = 1\nx = 2\nx = 1\n").unwrap();
        let p = Project::open(dir.path()).unwrap();
        (dir, p)
    }

    #[test]
    fn flags_survive_a_round_trip_and_find_the_nearest_copy() {
        let (_d, p) = project();
        let f = p.add_flag("a.py", 3, 3, "x = 1").unwrap();
        assert_eq!(p.flags().unwrap(), vec![f.clone()]);
        assert_eq!(f.locate(&p.read("a.py").unwrap()), Some(12..17));
        assert_eq!(f.locate("y = 3"), None);
        p.delete_flag(f.id).unwrap();
        // A deleted number is never used again.
        assert_eq!(p.add_flag("a.py", 1, 1, "x = 1").unwrap().id, 2);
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
                s.spawn(|| (0..5).for_each(|_| drop(p.add_flag("a.py", 1, 1, "x = 1").unwrap())));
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
            assert_eq!(splice(src, at.clone(), new, Some(Lang::Python)), want, "{new:?}");
        }
    }

    #[test]
    fn replacements_keep_windows_line_endings() {
        let src = "let a = 1;\r\nlet b = 2;\r\n";
        let out = splice(src, 0..10, "let a = 5;\nlet c = 6;", Some(Lang::JavaScript));
        assert_eq!(out, "let a = 5;\r\nlet c = 6;\r\nlet b = 2;\r\n");
    }
}
