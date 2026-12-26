//! A project that stays on GitHub. Its files are listed and read over the internet and kept in
//! memory only. What is stored on this computer is a small folder with its flags and words.
//! The project itself is downloaded when a change has to be saved.

use crate::ai::web;
use crate::store::{Project, is_listed};
use crate::{github, settings};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const RAW: &str = "https://raw.githubusercontent.com";
const LIST: &str = "online.json";
const PATIENCE: Duration = Duration::from_secs(20);
const PATIENCE_FOR_ALL: Duration = Duration::from_secs(120);
/// Larger projects are not read as a whole.
const MOST_AT_ONCE: u64 = 150_000_000;
const KEPT: usize = 80_000_000;

/// What is known about a project on GitHub without having it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Online {
    /// `owner/name`.
    pub repo: String,
    /// The exact state that is shown, so every file belongs to the same one.
    pub version: String,
    /// Each file that can be shown, and its size.
    pub files: BTreeMap<String, u64>,
}

fn home() -> Option<PathBuf> {
    Some(settings::folder()?.join("online"))
}

/// Only folders VibeLens made itself count, so no project can pass itself off as another one.
pub(crate) fn at(root: &Path) -> Option<Online> {
    if !root.starts_with(std::fs::canonicalize(home()?).ok()?) {
        return None;
    }
    let list = std::fs::read_to_string(root.join(".vibelens").join(LIST)).ok()?;
    serde_json::from_str::<Online>(&list).ok().filter(|o| github::is_name(&o.repo))
}

// -------------------------------------------------------------------- the key

/// Looking for a key starts other programs, so the answer is remembered.
static KEY: Mutex<Option<Option<String>>> = Mutex::new(None);

pub fn forget_key() {
    *KEY.lock().unwrap() = None;
}

fn key() -> Option<String> {
    if let Some(k) = KEY.lock().unwrap().clone() {
        return k;
    }
    let found = github::key(&settings::load().unwrap_or_default().prefs().github);
    *KEY.lock().unwrap() = Some(found.clone());
    found
}

/// Sign-ins are renewed now and then. A refusal is worth one look for a newer key.
fn with_key<T>(ask: impl Fn(Option<&str>) -> Result<T, String>) -> Result<T, String> {
    let first = key();
    let answer = ask(first.as_deref());
    if answer.as_ref().is_err_and(|e| ["GitHub 401", "GitHub 403", "GitHub 404"].iter().any(|c| e.starts_with(c))) {
        forget_key();
        let second = key();
        if second != first {
            return ask(second.as_deref());
        }
    }
    answer
}

// -------------------------------------------------------------------- the list

/// Gets the list of files and gives the small folder that stands for the project.
pub fn open(repo: &str) -> Result<PathBuf, String> {
    if !github::is_name(repo) {
        return Err(format!("{repo} is not the name of a project"));
    }
    let online = with_key(|k| list(github::API, repo, k))?;
    let folder = home().ok_or("no settings folder")?.join(repo);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    Project { root: folder.clone(), online: None }.change(LIST, |o: &mut Online| {
        *o = online;
        Ok(())
    })?;
    Ok(folder)
}

/// Whether there was something newer on GitHub.
pub fn refresh(root: &Path) -> Result<bool, String> {
    let root = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    let Some(old) = at(&root) else { return Ok(false) };
    if with_key(|k| latest(github::API, &old.repo, k))? == old.version {
        return Ok(false);
    }
    open(&old.repo).map(|_| true)
}

fn latest(api: &str, repo: &str, key: Option<&str>) -> Result<String, String> {
    let list = github::get(&format!("{api}/repos/{repo}/commits?per_page=1"), key)?;
    let version = list[0]["sha"].as_str().filter(|v| v.chars().all(|c| c.is_ascii_hexdigit()));
    Ok(version.ok_or("GitHub: this project is empty")?.to_string())
}

fn list(api: &str, repo: &str, key: Option<&str>) -> Result<Online, String> {
    const MOST: usize = 5000;
    let version = latest(api, repo, key)?;
    let tree = github::get(&format!("{api}/repos/{repo}/git/trees/{version}?recursive=1"), key)?;
    let files = tree["tree"]
        .as_array()
        .into_iter()
        .flatten()
        // A mode of 120000 is a link to another file, not a file.
        .filter(|f| f["type"] == "blob" && f["mode"] != "120000")
        .filter_map(|f| Some((f["path"].as_str().filter(|p| is_listed(p))?.to_string(), f["size"].as_u64()?)))
        .take(MOST)
        .collect();
    Ok(Online { repo: repo.into(), version, files })
}

// -------------------------------------------------------------------- the files

#[derive(Default)]
struct Kept {
    texts: HashMap<(String, String), Arc<str>>,
    size: usize,
}

static KEPT_TEXTS: Mutex<Option<Kept>> = Mutex::new(None);

impl Online {
    fn name(&self, file: &str) -> (String, String) {
        (format!("{}@{}", self.repo, self.version), file.to_string())
    }

    fn kept(&self, file: &str) -> Option<Arc<str>> {
        KEPT_TEXTS.lock().unwrap().as_ref()?.texts.get(&self.name(file)).cloned()
    }

    fn keep(&self, file: &str, text: &str) {
        let mut all = KEPT_TEXTS.lock().unwrap();
        let all = all.get_or_insert_default();
        if all.size + text.len() > KEPT {
            *all = Kept::default();
        }
        if all.texts.insert(self.name(file), text.into()).is_none() {
            all.size += text.len();
        }
    }

    /// Whether [`Self::text`] answers at once.
    pub fn has(&self, file: &str) -> bool {
        self.kept(file).is_some()
    }

    pub fn text(&self, file: &str) -> Result<String, String> {
        if let Some(t) = self.kept(file) {
            return Ok(t.to_string());
        }
        if !self.files.contains_key(file) {
            return Err(format!("{file} is not in this project"));
        }
        let text = with_key(|k| self.fetch(RAW, file, k))?;
        self.keep(file, &text);
        Ok(text)
    }

    fn fetch(&self, raw: &str, file: &str, key: Option<&str>) -> Result<String, String> {
        let path: Vec<String> = file.split('/').map(crate::account::encode).collect();
        let bytes = ask(&format!("{raw}/{}/{}/{}", self.repo, self.version, path.join("/")), key, PATIENCE)?
            .read_to_vec()
            .map_err(|e| format!("GitHub: {e}"))?;
        String::from_utf8(bytes).map_err(|_| format!("{file} is not text"))
    }

    /// Reads every file once, in one go, without writing anything to disk.
    pub fn texts(&self, largest: u64, each: impl FnMut(&str, &str)) -> Result<(), String> {
        let packed = with_key(|k| {
            ask(&format!("{}/repos/{}/tarball/{}", github::API, self.repo, self.version), k, PATIENCE_FOR_ALL)
        })?;
        self.unpack(packed.into_with_config().limit(MOST_AT_ONCE).reader(), largest, each)
    }

    fn unpack(&self, packed: impl Read, largest: u64, mut each: impl FnMut(&str, &str)) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("GitHub: {e}");
        let mut all = tar::Archive::new(flate2::read::GzDecoder::new(packed).take(MOST_AT_ONCE * 4));
        for entry in all.entries().map_err(fail)? {
            let mut entry = entry.map_err(fail)?;
            let path = entry.path().map_err(fail)?.to_string_lossy().replace('\\', "/");
            // Everything sits in one folder named after the version.
            let Some((_, file)) = path.split_once('/') else { continue };
            if entry.size() > largest || !self.files.contains_key(file) {
                continue;
            }
            let mut text = String::new();
            if entry.read_to_string(&mut text).is_ok() {
                self.keep(file, &text);
                each(file, &text);
            }
        }
        Ok(())
    }
}

fn ask(url: &str, key: Option<&str>, patience: Duration) -> Result<ureq::Body, String> {
    let mut ask = web(patience).get(url).header("User-Agent", "VibeLens");
    if let Some(k) = key {
        ask = ask.header("Authorization", format!("Bearer {k}"));
    }
    let reply = ask.call().map_err(|e| format!("GitHub: {e}"))?;
    let status = reply.status();
    if !status.is_success() {
        return Err(format!("GitHub {}: {}", status.as_u16(), status.canonical_reason().unwrap_or("no reason given")));
    }
    Ok(reply.into_body())
}

/// The project on this computer, downloaded now if it was still on GitHub.
/// Flags and words come along.
pub fn settled(project: &Project, stop: &AtomicBool) -> Result<Project, String> {
    let Some(o) = &project.online else { return Ok(project.clone()) };
    let to = github::bring(&o.repo, key().as_deref(), stop, Some(&project.root.join(".vibelens")))?;
    Project::open(&to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::tests::serve;

    fn online() -> Online {
        Online { repo: "a/one".into(), version: "abc123".into(), files: [("src/my app.py".to_string(), 6)].into() }
    }

    #[test]
    fn a_project_is_listed_without_getting_it() {
        let tree = r#"{"tree":[
            {"type":"tree","path":"src"},
            {"type":"blob","mode":"100644","path":"src/my app.py","size":6},
            {"type":"blob","mode":"120000","path":"src/link.py","size":6},
            {"type":"blob","mode":"100644","path":"node_modules/x/i.js","size":6},
            {"type":"blob","mode":"100644","path":".github/a.yml","size":6},
            {"type":"blob","mode":"100644","path":"logo.png","size":6}]}"#;
        let (at, seen) = serve(vec![r#"[{"sha":"abc123"}]"#.into(), tree.into()]);
        assert_eq!(list(&at, "a/one", Some("k1")).unwrap(), online());
        assert!(seen.recv().unwrap().starts_with("GET /repos/a/one/commits?per_page=1 "));
        assert!(seen.recv().unwrap().starts_with("GET /repos/a/one/git/trees/abc123?recursive=1 "));
        let (at, _seen) = serve(vec!["[]".into()]);
        assert!(list(&at, "a/one", None).unwrap_err().contains("empty"));
    }

    #[test]
    fn one_file_is_read_by_its_exact_version() {
        let (at, seen) = serve(vec!["x = 1\n".into()]);
        assert_eq!(online().fetch(&at, "src/my app.py", Some("k1")).unwrap(), "x = 1\n");
        let asked = seen.recv().unwrap();
        assert!(asked.starts_with("GET /a/one/abc123/src/my%20app.py "), "{asked}");
        assert!(asked.to_lowercase().contains("authorization: bearer k1"));
    }

    #[test]
    fn a_whole_project_is_read_without_touching_the_disk() {
        let mut pack = tar::Builder::new(flate2::write::GzEncoder::new(vec![], flate2::Compression::fast()));
        for (path, text) in [("a-one-abc/src/my app.py", "x = 2\n"), ("a-one-abc/other.py", "no")] {
            let mut head = tar::Header::new_gnu();
            head.set_size(text.len() as u64);
            head.set_mode(0o644);
            head.set_cksum();
            pack.append_data(&mut head, path, text.as_bytes()).unwrap();
        }
        let packed = pack.into_inner().unwrap().finish().unwrap();
        let o = Online { version: "abc999".into(), ..online() };
        let mut got = vec![];
        o.unpack(&packed[..], 100, |f, t| got.push((f.to_string(), t.to_string()))).unwrap();
        assert_eq!(got, [("src/my app.py".to_string(), "x = 2\n".to_string())]);
        // Opening that file no longer needs the internet.
        assert!(o.has("src/my app.py") && !online().has("src/my app.py"));
        assert_eq!(o.text("src/my app.py").unwrap(), "x = 2\n");
        assert!(o.text("../secret").is_err());
    }
}
