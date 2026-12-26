//! Finding projects on GitHub, and bringing one from there or from GitLab to this computer.

use crate::account::{base64url, encode};
use crate::ai::{find, first_line, web};
use crate::gitlab;
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub(crate) const API: &str = "https://api.github.com";
const SITE: &str = "https://github.com";
const PATIENCE: Duration = Duration::from_secs(20);
/// Where a person makes a key, with the right box already ticked.
pub const KEY_PAGE: &str = "https://github.com/settings/tokens/new?scopes=repo&description=VibeLens";
pub const GIT_PAGE: &str = "https://git-scm.com/downloads";

#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    /// `owner/name`, or `gitlab.com/group/name`.
    pub name: String,
    pub about: String,
    pub private: bool,
}

/// The key to use: the one typed into VibeLens, or whatever this computer already signs in to GitHub with.
pub fn key(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if !typed.is_empty() {
        return Some(typed.to_string());
    }
    let gh = quiet("gh", &["auth", "token", "--hostname", "github.com"], "");
    let git = || {
        let told = quiet("git", &["credential", "fill"], "protocol=https\nhost=github.com\n\n")?;
        told.lines().find_map(|l| l.strip_prefix("password=")).map(str::to_string)
    };
    gh.or_else(git).map(|k| k.trim().to_string()).filter(|k| !k.is_empty())
}

/// Runs a program that must not ask anything, and gives what it printed if all went well.
fn quiet(program: &str, args: &[&str], input: &str) -> Option<String> {
    let mut child =
        command(program)?.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    child.stdin.take()?.write_all(input.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn command(program: &str) -> Option<Command> {
    let mut c = Command::new(find(program)?);
    c.env("GIT_TERMINAL_PROMPT", "0").env("GCM_INTERACTIVE", "never").env("GIT_ASKPASS", "").env("SSH_ASKPASS", "");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(NO_WINDOW);
    }
    Some(c)
}

pub(crate) fn get(url: &str, key: Option<&str>) -> Result<Value, String> {
    get_from("GitHub", url, key)
}

pub(crate) fn get_from(site: &str, url: &str, key: Option<&str>) -> Result<Value, String> {
    let mut ask = web(PATIENCE).get(url).header("User-Agent", "VibeLens").header("Accept", "application/json");
    if let Some(k) = key {
        ask = ask.header("Authorization", format!("Bearer {k}"));
    }
    let mut reply = ask.call().map_err(|e| format!("{site}: {e}"))?;
    let status = reply.status();
    let text = reply.body_mut().read_to_string().map_err(|e| format!("{site}: {e}"))?;
    let json: Value = serde_json::from_str(&text).unwrap_or_default();
    if status.is_success() {
        return Ok(json);
    }
    Err(format!("{site} {}: {}", status.as_u16(), first_line(json["message"].as_str().unwrap_or("no reason given"))))
}

fn repos(list: &Value) -> Vec<Repo> {
    let one = |r: &Value| {
        Some(Repo {
            name: r["full_name"].as_str().filter(|n| is_name(n))?.to_string(),
            about: r["description"].as_str().unwrap_or("").to_string(),
            private: r["private"].as_bool().unwrap_or(false),
        })
    };
    list.as_array().into_iter().flatten().filter_map(one).collect()
}

/// The projects this key belongs to, the latest first.
pub fn mine(key: &str) -> Result<Vec<Repo>, String> {
    mine_at(API, key)
}

fn mine_at(api: &str, key: &str) -> Result<Vec<Repo>, String> {
    const PAGE: usize = 100;
    let mut out = vec![];
    // The person's own come before those of teams they belong to, however busy the teams are.
    for whose in ["owner", "collaborator,organization_member"] {
        for page in 1..=3 {
            let list = get(
                &format!("{api}/user/repos?sort=pushed&affiliation={whose}&per_page={PAGE}&page={page}"),
                Some(key),
            )?;
            let size = list.as_array().map_or(0, Vec::len);
            out.extend(repos(&list));
            if size < PAGE {
                break;
            }
        }
    }
    Ok(out)
}

/// Public projects with these words in their name or description.
pub fn search(words: &str, key: Option<&str>) -> Result<Vec<Repo>, String> {
    search_at(API, words, key)
}

fn search_at(api: &str, words: &str, key: Option<&str>) -> Result<Vec<Repo>, String> {
    let words = plain(words);
    if words.starts_with(gitlab::SITE) {
        return Ok(vec![]);
    }
    // `owner/name` and copied addresses name one project.
    if let Some((owner, name)) = words.split_once('/') {
        let name = name.split('/').next().unwrap_or("").trim_end_matches(".git");
        let whole = format!("{}/{name}", owner.trim());
        if is_name(&whole)
            && let Ok(r) = get(&format!("{api}/repos/{whole}"), key)
        {
            return Ok(repos(&Value::Array(vec![r])));
        }
    }
    // Signs such as `:` have a meaning of their own in GitHub's search.
    let words: String = words.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { ' ' }).collect();
    if words.trim().is_empty() {
        return Ok(vec![]);
    }
    Ok(repos(&get(&format!("{api}/search/repositories?per_page=20&q={}", encode(words.trim())), key)?["items"]))
}

pub(crate) fn without_scheme(words: &str) -> &str {
    let w = words.trim();
    let w = w.strip_prefix("https://").or_else(|| w.strip_prefix("http://")).unwrap_or(w);
    let w = w.strip_prefix("www.").unwrap_or(w);
    // Copied addresses often end in `?tab=…` or `#readme`. "c# editor" is not an address.
    match w.find(['?', '#']) {
        Some(i) if w[..i].contains('/') => &w[..i],
        _ => w,
    }
}

fn plain(words: &str) -> &str {
    let w = without_scheme(words);
    w.strip_prefix("github.com/").unwrap_or(w)
}

/// Whether what was typed fits: "lemon ai" finds `octocat/Lemon-AI`.
pub fn fits(repo: &Repo, words: &str) -> bool {
    let simple = |t: &str| t.to_lowercase().replace(['-', '_', '.', '/'], " ");
    let all = format!("{} {}", simple(&repo.name), simple(&repo.about));
    let joined = simple(&repo.name).replace(' ', "");
    simple(plain(words)).split_whitespace().all(|w| all.contains(w) || joined.contains(w))
}

/// Names come from the web and become part of a path and of a command.
pub(crate) fn is_name(full: &str) -> bool {
    full.split_once('/')
        .is_some_and(|(a, b)| is_part(a) && (is_part(b) || b != ".git" && b.strip_prefix('.').is_some_and(is_part)))
}

pub(crate) fn is_part(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with(['.', '-'])
        && !p.ends_with('.')
        && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// Whether this names a project on GitHub or on GitLab.
pub(crate) fn is_project(repo: &str) -> bool {
    if repo.starts_with(gitlab::SITE) { gitlab::path(repo).is_some() } else { is_name(repo) }
}

/// The folder downloaded projects go to.
pub fn shelf() -> Option<PathBuf> {
    if let Some(f) = std::env::var_os("VIBELENS_PROJECTS") {
        return Some(f.into());
    }
    Some(dirs::home_dir()?.join("VibeLens"))
}

fn place(shelf: &Path, repo: &str) -> PathBuf {
    repo.split('/').fold(shelf.to_path_buf(), |at, part| at.join(part))
}

/// Where this project is, if it was downloaded before.
pub fn here(repo: &str) -> Option<PathBuf> {
    Some(place(&shelf()?, repo)).filter(|p| p.join(".git").exists())
}

/// Downloads a project, or finds the copy that is here already.
/// `carry` is a folder with flags and words that belong to it.
pub fn bring(repo: &str, key: Option<&str>, stop: &AtomicBool, carry: Option<&Path>) -> Result<PathBuf, String> {
    let shelf = shelf().ok_or("no home folder")?;
    // The key is for GitHub only.
    let (from, key) = match gitlab::path(repo) {
        Some(_) => (format!("https://{repo}.git"), None),
        None => (format!("{SITE}/{repo}.git"), key),
    };
    bring_from(&from, &shelf, repo, key, stop, carry)
}

fn bring_from(
    from: &str,
    shelf: &Path,
    repo: &str,
    key: Option<&str>,
    stop: &AtomicBool,
    carry: Option<&Path>,
) -> Result<PathBuf, String> {
    if !is_project(repo) {
        return Err(format!("{repo} is not the name of a project"));
    }
    let to = place(shelf, repo);
    if to.join(".git").exists() {
        return Ok(to);
    }
    if to.exists() {
        return Err(format!("{} is in the way", to.display()));
    }
    let home = to.parent().ok_or("no folder")?;
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    // Only a finished download gets the real name, so a stopped one is never taken for it.
    let part = tempfile::Builder::new().prefix(".download-").tempdir_in(home).map_err(|e| e.to_string())?;
    let inside = part.path().join("project");
    let mut git = command("git").ok_or("git was not found on this computer")?;
    git.args(["clone", "--quiet", "--depth", "1", "--", from]).arg(&inside);
    if let Some(k) = key {
        // Handed over quietly: other programs can see a command line, and git would keep an address.
        let basic = base64url(format!("x-access-token:{k}").as_bytes()).replace('-', "+").replace('_', "/");
        let pad = "=".repeat((4 - basic.len() % 4) % 4);
        git.env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", format!("http.{SITE}/.extraHeader"))
            .env("GIT_CONFIG_VALUE_0", format!("Authorization: Basic {basic}{pad}"));
    }
    let mut child = git
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git: {e}"))?;
    let mut errors = child.stderr.take().ok_or("no errors")?;
    let said = std::thread::spawn(move || {
        let mut t = vec![];
        let _ = errors.read_to_end(&mut t);
        String::from_utf8_lossy(&t).into_owned()
    });
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("cancelled".into());
        }
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None => std::thread::sleep(Duration::from_millis(60)),
        }
    };
    if !status.success() {
        let said = said.join().unwrap_or_default();
        let why = said.lines().find(|l| l.starts_with("fatal") || l.starts_with("error")).unwrap_or(&said);
        return Err(first_line(why));
    }
    if let Some(from) = carry {
        let into = inside.join(".vibelens");
        // A project may hold links that lead out of it.
        let is_link = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
        if is_link(&into) {
            std::fs::remove_file(&into).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(&into).map_err(|e| e.to_string())?;
        for f in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if ["flags", "words-", "names-", "topics-"].iter().any(|s| name.starts_with(s)) {
                if is_link(&into.join(&name)) {
                    std::fs::remove_file(into.join(&name)).map_err(|e| e.to_string())?;
                }
                std::fs::copy(f.path(), into.join(&name)).map_err(|e| e.to_string())?;
            }
        }
    }
    match std::fs::rename(&inside, &to) {
        // Two downloads at once, from the window and a phone: the first one counts.
        Err(e) if !to.join(".git").exists() => Err(e.to_string()),
        _ => Ok(to),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::tests::serve;

    fn repo(name: &str, about: &str) -> Repo {
        Repo { name: name.into(), about: about.into(), private: false }
    }

    #[test]
    fn loose_words_find_a_project() {
        let r = repo("octocat/Lemon-AI", "A chat app");
        for w in ["lemon ai", "LEMON", "lemonai", "octocat/lemon", "chat", "", "https://github.com/octocat/Lemon-AI"] {
            assert!(fits(&r, w), "{w}");
        }
        assert!(!fits(&r, "lemon keyboard"));
    }

    #[test]
    fn own_and_public_projects_are_listed() {
        let list =
            r#"[{"full_name":"a/one","private":true,"description":null},{"full_name":"../evil","private":false}]"#;
        let team = r#"[{"full_name":"team/big","private":true,"description":"Big"}]"#;
        let (at, seen) = serve(vec![list.into(), team.into()]);
        let got = mine_at(&at, "k1").unwrap();
        assert_eq!(
            got.iter().map(|r| (r.name.as_str(), r.private)).collect::<Vec<_>>(),
            [("a/one", true), ("team/big", true)]
        );
        assert!(seen.recv().unwrap().to_lowercase().contains("authorization: bearer k1"));

        let (at, seen) = serve(vec![r#"{"items":[{"full_name":"b/two","description":"Two"}]}"#.into()]);
        assert_eq!(search_at(&at, "two: user", None).unwrap(), [repo("b/two", "Two")]);
        let asked = seen.recv().unwrap();
        assert!(asked.starts_with("GET /search/repositories?per_page=20&q=two%20%20user "), "{asked}");
        assert!(!asked.to_lowercase().contains("authorization"));

        let (at, seen) = serve(vec![r#"{"full_name":"b/two","description":"Two"}"#.into()]);
        assert_eq!(search_at(&at, "https://github.com/b/two.git", None).unwrap(), [repo("b/two", "Two")]);
        assert!(seen.recv().unwrap().starts_with("GET /repos/b/two "));
    }

    #[test]
    fn names_cannot_leave_the_folder() {
        for bad in ["../x", "a/..", "a/../b", "-a/b", "a/-b", "a", "a/b c", "a/", "/a"] {
            assert!(!is_name(bad), "{bad}");
        }
        assert!(is_name("octocat/Lemon-AI") && is_name("a/b.js"));
        assert!(is_project("a/b") && is_project("gitlab.com/a/b/c") && !is_project("gitlab.com/a"));
        assert_eq!(place(Path::new("s"), "gitlab.com/a/b"), Path::new("s").join("gitlab.com").join("a").join("b"));
    }

    #[test]
    fn a_project_is_brought_once_and_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (from, shelf) = (dir.path().join("from"), dir.path().join("shelf"));
        let git = |args: &[&str]| {
            assert!(command("git").unwrap().args(args).current_dir(dir.path()).status().unwrap().success(), "{args:?}");
        };
        git(&["init", "-q", "from"]);
        std::fs::write(from.join("a.py"), "x = 1\n").unwrap();
        git(&["-C", "from", "add", "."]);
        git(&["-C", "from", "-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "one"]);
        let source = format!("file://{}", from.display().to_string().replace('\\', "/"));
        let go = AtomicBool::new(false);
        let notes = dir.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        for f in ["flags.json", "words-en.json", "online.json", ".lock"] {
            std::fs::write(notes.join(f), "{}").unwrap();
        }
        let to = bring_from(&source, &shelf, "me/thing", Some("secret-key"), &go, Some(&notes)).unwrap();
        assert_eq!(to, shelf.join("me").join("thing"));
        assert!(to.join("a.py").exists());
        // Flags and words come along. What only made sense on GitHub does not.
        assert!(to.join(".vibelens/flags.json").exists() && to.join(".vibelens/words-en.json").exists());
        assert!(!to.join(".vibelens/online.json").exists());
        let config = std::fs::read_to_string(to.join(".git/config")).unwrap();
        assert!(!config.contains("extraHeader") && !config.contains("secret"), "{config}");
        // The copy that is here stays as the person left it.
        std::fs::write(to.join("a.py"), "x = 2\n").unwrap();
        bring_from(&source, &shelf, "me/thing", None, &go, None).unwrap();
        assert_eq!(std::fs::read_to_string(to.join("a.py")).unwrap(), "x = 2\n");

        assert!(bring_from("file:///no/such/place", &shelf, "me/none", None, &go, None).is_err());
        assert_eq!(
            bring_from(&source, &shelf, "me/late", None, &AtomicBool::new(true), None).unwrap_err(),
            "cancelled"
        );
        let left: Vec<_> = std::fs::read_dir(shelf.join("me")).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["thing"]);
    }
}
