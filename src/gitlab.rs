//! Finding public projects on GitLab and listing their files.
//!
//! Everywhere else such a project is called `gitlab.com/group/name`, so it cannot be mistaken for
//! one on GitHub. No key is ever sent to GitLab.

use crate::account::encode;
use crate::github::{Repo, get_from, is_part, without_scheme};
use crate::store::is_listed;
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) const API: &str = "https://gitlab.com/api/v4";
pub(crate) const SITE: &str = "gitlab.com/";
pub(crate) const NAME: &str = "GitLab";

/// The name on GitLab, if the project is there. Groups can sit inside groups.
pub(crate) fn path(repo: &str) -> Option<&str> {
    repo.strip_prefix(SITE).filter(|p| is_path(p))
}

fn is_path(p: &str) -> bool {
    (2..=21).contains(&p.split('/').count()) && p.split('/').all(is_part)
}

fn one(p: &Value) -> Option<Repo> {
    Some(Repo {
        name: format!("{SITE}{}", p["path_with_namespace"].as_str().filter(|n| is_path(n))?),
        about: p["description"].as_str().unwrap_or("").to_string(),
        private: p["visibility"].as_str().is_some_and(|v| v != "public"),
    })
}

/// Public projects with these words in their name or description, the most liked first.
pub fn search(words: &str) -> Result<Vec<Repo>, String> {
    search_at(API, words)
}

fn search_at(api: &str, words: &str) -> Result<Vec<Repo>, String> {
    let words = without_scheme(words);
    if words.starts_with("github.com/") {
        return Ok(vec![]);
    }
    // `group/name` and copied addresses name one project.
    let words = words.strip_prefix(SITE).unwrap_or(words).split("/-/").next().unwrap_or("").trim_end_matches('/');
    let whole = words.strip_suffix(".git").unwrap_or(words);
    if is_path(whole)
        && let Ok(p) = get_from(NAME, &format!("{api}/projects/{}", encode(whole)), None)
    {
        return Ok(one(&p).into_iter().collect());
    }
    let words = whole.replace('/', " ");
    if words.trim().is_empty() {
        return Ok(vec![]);
    }
    let ask = format!("{api}/projects?order_by=star_count&per_page=20&simple=true&search={}", encode(words.trim()));
    Ok(get_from(NAME, &ask, None)?.as_array().into_iter().flatten().filter_map(one).collect())
}

fn project(api: &str, path: &str) -> String {
    format!("{api}/projects/{}/repository", encode(path))
}

pub(crate) fn latest(api: &str, path: &str) -> Result<String, String> {
    let list = get_from(NAME, &format!("{}/commits?per_page=1", project(api, path)), None)?;
    let version = list[0]["id"].as_str().filter(|v| v.chars().all(|c| c.is_ascii_hexdigit()));
    Ok(version.ok_or("GitLab: this project is empty")?.to_string())
}

/// The files that can be shown. GitLab does not say how large they are, so each has a size of 0.
pub(crate) fn files(api: &str, path: &str, version: &str, most: usize) -> Result<BTreeMap<String, u64>, String> {
    // GitLab gives a list in small pages, so several are asked for at once.
    const PAGE: usize = 100;
    const AT_ONCE: usize = 8;
    const MOST_PAGES: usize = 160;
    let page = |n: usize| {
        let ask = format!("{}/tree?ref={version}&recursive=true&per_page={PAGE}&page={n}", project(api, path));
        get_from(NAME, &ask, None)
    };
    let mut files = BTreeMap::new();
    for first in (1..=MOST_PAGES).step_by(AT_ONCE) {
        let pages: Vec<_> = std::thread::scope(|s| {
            let asked: Vec<_> = (first..first + AT_ONCE).map(|n| s.spawn(move || page(n))).collect();
            asked.into_iter().map(|a| a.join().unwrap_or_else(|_| Err("GitLab: no answer".into()))).collect()
        });
        for list in pages {
            let list = list?;
            let list = list.as_array().ok_or("GitLab: no list of files")?;
            // A mode of 120000 is a link to another file, not a file.
            let seen = list.iter().filter(|f| f["type"] == "blob" && f["mode"] != "120000");
            files.extend(seen.filter_map(|f| Some((f["path"].as_str().filter(|p| is_listed(p))?.to_string(), 0))));
            if list.len() < PAGE || files.len() >= most {
                while files.len() > most {
                    files.pop_last();
                }
                return Ok(files);
            }
        }
    }
    Ok(files)
}

pub(crate) fn file(api: &str, path: &str, version: &str, file: &str) -> String {
    format!("{}/files/{}/raw?ref={version}", project(api, path), encode(file))
}

pub(crate) fn archive(api: &str, path: &str, version: &str) -> String {
    format!("{}/archive.tar.gz?sha={version}", project(api, path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::tests::serve;

    #[test]
    fn projects_are_found_by_words_and_by_address() {
        let list = r#"[{"path_with_namespace":"a/b/two","description":null,"visibility":"public"},
            {"path_with_namespace":"../evil","visibility":"public"}]"#;
        let two = Repo { name: "gitlab.com/a/b/two".into(), about: String::new(), private: false };
        let (at, seen) = serve(vec![list.into()]);
        assert_eq!(search_at(&at, "two words").unwrap(), std::slice::from_ref(&two));
        let asked = seen.recv().unwrap();
        assert!(asked.contains("&search=two%20words ") && !asked.to_lowercase().contains("authorization"), "{asked}");

        let project = r#"{"path_with_namespace":"a/b/two","visibility":"public"}"#;
        for typed in ["https://gitlab.com/a/b/two/-/tree/main?x=1", "gitlab.com/a/b/two.git", "a/b/two/"] {
            let (at, seen) = serve(vec![project.into()]);
            assert_eq!(search_at(&at, typed).unwrap(), std::slice::from_ref(&two), "{typed}");
            assert!(seen.recv().unwrap().starts_with("GET /projects/a%2Fb%2Ftwo "));
        }
        // An address on GitHub is none of GitLab's business.
        assert_eq!(search_at("http://127.0.0.1:9", "https://github.com/a/b").unwrap(), []);
    }

    #[test]
    fn names_stay_inside_their_folder() {
        assert_eq!(path("gitlab.com/a/b/c.d"), Some("a/b/c.d"));
        for bad in ["a/b", "gitlab.com/a", "gitlab.com/a/../b", "gitlab.com//b", "gitlab.com/a/-b", "gitlab.com/a/b "] {
            assert_eq!(path(bad), None, "{bad}");
        }
    }
}
