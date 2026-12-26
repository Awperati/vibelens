//! Which files of a project use which others, found by reading the names they mention.
//!
//! This looks at text, not at meaning. It only reports what leads to exactly one file.

use crate::store::Project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// File → the files it uses.
pub type Uses = BTreeMap<String, BTreeSet<String>>;

#[derive(Default, Serialize, Deserialize)]
struct Remembered {
    version: String,
    uses: Uses,
}

const LARGEST: u64 = 600_000;
const KEPT: &str = "links.json";

/// Endings that are often left out when a file is mentioned.
const ENDINGS: &[&str] = &[
    "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "rs", "java", "kt", "cs", "vue", "svelte", "json", "css", "scss",
    "dart", "rb", "php", "lua", "swift", "scala", "go",
];
/// In these languages a file may use another without naming it, only by what it defines.
const BY_NAME: &[&str] = &["gd", "cs", "java", "kt", "swift", "scala"];

pub fn all(project: &Project) -> Result<Uses, String> {
    let files = project.files();
    let version = project.online.as_ref().map(|o| o.version.clone());
    if let Some(v) = &version
        && let Ok(r) = project.load::<Remembered>(KEPT)
        && r.version == *v
    {
        return Ok(r.uses);
    }
    let index = Index::new(&files);
    let mut seen = Seen::default();
    match &project.online {
        Some(o) => o.texts(LARGEST, |f, t| seen.read(&index, f, t))?,
        None => {
            for f in &files {
                if let Ok(t) = project.read(f)
                    && t.len() as u64 <= LARGEST
                {
                    seen.read(&index, f, &t);
                }
            }
        }
    }
    let uses = seen.finish();
    if let Some(version) = version {
        let _ = project.change(KEPT, |r: &mut Remembered| {
            *r = Remembered { version, uses: uses.clone() };
            Ok(())
        });
    }
    Ok(uses)
}

fn ending(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file).rsplit_once('.').map_or("", |(_, e)| e)
}

fn folder(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(d, _)| d)
}

fn join(dir: &str, rest: &str) -> Option<String> {
    let mut out: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for p in rest.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            p => out.push(p),
        }
    }
    Some(out.join("/"))
}

/// Finds files by whole path or by the last parts of one.
struct Index<'a> {
    files: HashSet<&'a str>,
    /// Last part without its ending → files.
    tails: HashMap<&'a str, Vec<&'a str>>,
    folders: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> Index<'a> {
    fn new(files: &'a [String]) -> Self {
        let (mut tails, mut folders) = (HashMap::<_, Vec<_>>::new(), HashMap::<_, Vec<_>>::new());
        for f in files {
            let last = f.rsplit('/').next().unwrap_or(f);
            tails.entry(last.split('.').next().unwrap_or(last)).or_default().push(f.as_str());
            folders.entry(folder(f)).or_default().push(f.as_str());
        }
        Self { files: files.iter().map(String::as_str).collect(), tails, folders }
    }

    /// The file at a path, whose ending may be missing.
    fn at(&self, path: &str) -> Option<&'a str> {
        let get = |p: &str| self.files.get(p).copied();
        if path.is_empty() {
            return None;
        }
        get(path)
            .or_else(|| ENDINGS.iter().find_map(|e| get(&format!("{path}.{e}"))))
            // TypeScript is mentioned by the name it has after it was built.
            .or_else(|| {
                let bare = path.strip_suffix(".js").or_else(|| path.strip_suffix(".jsx"))?;
                ["ts", "tsx"].iter().find_map(|e| get(&format!("{bare}.{e}")))
            })
            .or_else(|| ENDINGS.iter().find_map(|e| get(&format!("{path}/index.{e}"))))
            .or_else(|| get(&format!("{path}/__init__.py")))
            .or_else(|| get(&format!("{path}/mod.rs")))
    }

    /// The only file whose path ends like this.
    fn tail(&self, end: &str) -> Option<&'a str> {
        let last = end.rsplit('/').next()?;
        let stem = last.split('.').next()?;
        let fits = |f: &str| {
            let bare = f.rsplit_once('.').map_or(f, |(b, _)| b);
            [f, bare].iter().any(|p| p.strip_suffix(end).is_some_and(|r| r.is_empty() || r.ends_with('/')))
        };
        let mut found = self.tails.get(stem)?.iter().filter(|f| fits(f));
        found.next().filter(|_| found.next().is_none()).copied()
    }

    /// What a piece of quoted text stands for.
    fn quoted(&self, from: &str, text: &str) -> Option<&'a str> {
        let text = text.split(['?', '#']).next()?;
        let dir = folder(from);
        if text.starts_with("./") || text.starts_with("../") {
            return self.at(&join(dir, text)?);
        }
        if let Some(t) = text.strip_prefix("res://") {
            return self.at(t);
        }
        if let Some(t) = text.strip_prefix("@/").or_else(|| text.strip_prefix("~/")) {
            return self.at(t).or_else(|| self.at(&format!("src/{t}"))).or_else(|| self.tail(t));
        }
        if text.contains("://") {
            return None;
        }
        let bare = text.trim_start_matches('/');
        if !bare.contains('/') {
            // A lone word is only a file when it says so.
            let exact = |p: String| self.files.get(p.as_str()).copied();
            return bare.contains('.').then(|| exact(join(dir, bare)?).or_else(|| exact(bare.into())))?;
        }
        if ending(from) == "go" {
            let mut rest = bare;
            loop {
                if let Some(all) = self.folders.get(rest) {
                    let same = format!("{rest}/{}.go", rest.rsplit('/').next()?);
                    let mut go = all.iter().filter(|f| f.ends_with(".go") && !f.ends_with("_test.go"));
                    return self.files.get(same.as_str()).or_else(|| go.next()).copied();
                }
                rest = rest.split_once('/')?.1;
            }
        }
        self.at(&join(dir, bare)?).or_else(|| self.at(bare)).or_else(|| self.tail(bare))
    }

    /// What `a.b.C` stands for. The last parts may name something inside the file.
    fn dotted(&self, from: &str, name: &str) -> Option<&'a str> {
        let dots = name.len() - name.trim_start_matches('.').len();
        let path = name.trim_start_matches('.').replace("::", "/").replace(['.', '\\'], "/");
        if dots > 0 {
            let mut dir = folder(from);
            for _ in 1..dots {
                dir = folder(dir);
            }
            let whole = join(dir, &path)?;
            return self.at(&whole).or_else(|| self.at(folder(&whole)));
        }
        let mut path = path.as_str();
        for _ in 0..3 {
            let near = join(folder(from), path)?;
            let found =
                self.at(&near).or_else(|| self.at(path)).or_else(|| path.contains('/').then(|| self.tail(path))?);
            if found.is_some() {
                return found;
            }
            path = path.rsplit_once('/')?.0;
        }
        None
    }

    /// Rust names its own files from the root of the program.
    fn crate_path(&self, from: &str, path: &str) -> Option<&'a str> {
        let root = from.rfind("src/").map(|i| &from[..i + 3])?;
        let mut path = path.replace("::", "/");
        loop {
            if let Some(f) = self.at(&format!("{root}/{path}")) {
                return Some(f);
            }
            path = path.rsplit_once('/')?.0.to_string();
        }
    }
}

#[derive(Default)]
struct Seen {
    uses: Uses,
    /// A name that begins with a capital → the files that define it.
    makers: HashMap<String, BTreeSet<String>>,
    /// File → such names it mentions.
    mentions: HashMap<String, HashSet<String>>,
}

impl Seen {
    fn read(&mut self, index: &Index, file: &str, text: &str) {
        const LONGEST_LINE: usize = 1000;
        let kind = ending(file);
        // Prose and data mention files without using them.
        if matches!(kind, "md" | "txt" | "csv" | "json" | "yaml" | "yml" | "toml") {
            return;
        }
        let mut found = BTreeSet::new();
        for line in text.lines().map(str::trim).filter(|l| l.len() <= LONGEST_LINE) {
            let note = ["//", "/*", "*", "<!--", "--"].iter().any(|s| line.starts_with(s))
                || (line.starts_with('#') && !line.starts_with("#include"));
            if note {
                continue;
            }
            for t in quoted(line) {
                found.extend(index.quoted(file, t));
            }
            self.imports(index, file, line, &mut found);
            if BY_NAME.contains(&kind) {
                self.names(file, line);
            }
        }
        found.remove(file);
        if !found.is_empty() {
            self.uses.entry(file.into()).or_default().extend(found.into_iter().map(String::from));
        }
    }

    fn imports<'a>(&self, index: &Index<'a>, file: &str, line: &str, found: &mut BTreeSet<&'a str>) {
        let name_end = |c: char| !(c.is_alphanumeric() || "_.:\\".contains(c));
        let kind = ending(file);
        if kind == "rs" {
            for (i, _) in line.match_indices("crate::") {
                let path = line[i + 7..].split(name_end).next().unwrap_or("");
                found.extend(index.crate_path(file, path.trim_end_matches(':')));
                // `use crate::{a, b::C}`
                if let Some(many) = line[i + 7..].strip_prefix('{') {
                    for one in many.split(['}', ',']).map(|o| o.trim().split(name_end).next().unwrap_or("")) {
                        found.extend(index.crate_path(file, one.trim_end_matches(':')).filter(|_| !one.is_empty()));
                    }
                }
            }
            if let Some(m) = line.trim_start_matches("pub ").strip_prefix("mod ").and_then(|m| m.strip_suffix(';')) {
                let own = file.strip_suffix(".rs").unwrap_or(file);
                let near = format!("{}/{m}", folder(file));
                found.extend(index.at(near.trim_start_matches('/')).or_else(|| index.at(&format!("{own}/{m}"))));
            }
            return;
        }
        if !matches!(kind, "py" | "java" | "kt" | "scala" | "php" | "gd") {
            return;
        }
        if let Some(rest) = line.strip_prefix("from ")
            && let Some((from, what)) = rest.split_once(" import ")
        {
            for one in what.split(',') {
                let one = one.trim_matches(['(', ' ']).split(name_end).next().unwrap_or("");
                let dot = if from.ends_with('.') { "" } else { "." };
                found.extend(index.dotted(file, &format!("{}{dot}{one}", from.trim())));
            }
            found.extend(index.dotted(file, from.trim()).filter(|_| !from.trim().trim_matches('.').is_empty()));
        } else if let Some(rest) = line.strip_prefix("import ").or_else(|| line.strip_prefix("use ")) {
            for one in rest.trim_start_matches("static ").split(',') {
                let one = one.trim().split(name_end).next().unwrap_or("").trim_end_matches('.');
                found.extend(index.dotted(file, one).filter(|_| !one.is_empty()));
            }
        }
    }

    fn names(&mut self, file: &str, line: &str) {
        let mut before = "";
        for w in line.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()) {
            if w.len() > 3 && w.starts_with(char::is_uppercase) {
                let makes =
                    ["class", "class_name", "struct", "interface", "enum", "object", "protocol", "record", "trait"];
                if makes.contains(&before) {
                    self.makers.entry(w.into()).or_default().insert(file.into());
                } else {
                    self.mentions.entry(file.into()).or_default().insert(w.into());
                }
            }
            before = w;
        }
    }

    fn finish(mut self) -> Uses {
        for (file, names) in &self.mentions {
            for n in names {
                if let Some(makers) = self.makers.get(n)
                    && let (1, Some(maker)) = (makers.len(), makers.first())
                    && maker != file
                    && ending(maker) == ending(file)
                {
                    self.uses.entry(file.clone()).or_default().insert(maker.clone());
                }
            }
        }
        self.uses
    }
}

/// The pieces of text between quotes that could be the name of a file.
fn quoted(line: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut rest = line;
    while let Some(i) = rest.find(['"', '\'', '`', '<', '(']) {
        let end = match rest.as_bytes()[i] {
            b'<' => '>',
            b'(' => ')',
            q => q as char,
        };
        rest = &rest[i + 1..];
        let Some(j) = rest.find(end) else { continue };
        let t = &rest[..j];
        if t.len() < 200 && t.contains(['.', '/']) && !t.contains([' ', '"', '\'', '(', '{', '$', '*', '<']) {
            out.push(t);
            rest = &rest[j + 1..];
        } else if !matches!(end, '>' | ')') {
            rest = &rest[j + 1..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(files: &[(&str, &str)]) -> Vec<String> {
        let names: Vec<String> = files.iter().map(|f| f.0.to_string()).collect();
        let index = Index::new(&names);
        let mut seen = Seen::default();
        for (f, t) in files {
            seen.read(&index, f, t);
        }
        seen.finish().iter().flat_map(|(f, to)| to.iter().map(move |t| format!("{f} > {t}"))).collect()
    }

    #[test]
    fn the_web() {
        let app = "import { a } from './chat/room.js';\nimport React from 'react';\nimport x from \"@/lib/store\";\n// import './old';\nconst p = await import('../electron/main.mjs');\n";
        let got = trace(&[
            ("src/app.tsx", app),
            ("src/chat/room.ts", ""),
            ("src/lib/store/index.ts", ""),
            ("src/old.ts", ""),
            ("src/react.ts", ""),
            ("electron/main.mjs", "path.join(__dirname, 'preload.cjs')"),
            ("electron/preload.cjs", ""),
            ("index.html", "<script src=\"/src/app.tsx\"></script><link href=\"style.css\">"),
            ("style.css", ""),
        ]);
        assert_eq!(
            got,
            [
                "electron/main.mjs > electron/preload.cjs",
                "index.html > src/app.tsx",
                "index.html > style.css",
                "src/app.tsx > electron/main.mjs",
                "src/app.tsx > src/chat/room.ts",
                "src/app.tsx > src/lib/store/index.ts",
            ]
        );
    }

    #[test]
    fn python_rust_go_and_c() {
        let got = trace(&[
            ("pkg/a.py", "from .b import thing\nfrom . import c\nimport pkg.d as d, os\nfrom pkg.sub import e\n"),
            ("pkg/b.py", ""),
            ("pkg/c.py", ""),
            ("pkg/d.py", ""),
            ("pkg/sub/e.py", ""),
            ("src/main.rs", "mod ai;\nuse crate::app::map::Map;\nuse crate::{ai, app::theme};\n"),
            ("src/ai.rs", ""),
            ("src/app/map.rs", ""),
            ("src/app/theme.rs", ""),
            ("cmd/x.go", "import \"example.com/me/thing/internal/store\""),
            ("internal/store/store.go", ""),
            ("internal/store/a.go", ""),
            ("lib/x.c", "#include \"x.h\"\n#include <stdio.h>\n"),
            ("lib/x.h", ""),
        ]);
        assert_eq!(
            got,
            [
                "cmd/x.go > internal/store/store.go",
                "lib/x.c > lib/x.h",
                "pkg/a.py > pkg/b.py",
                "pkg/a.py > pkg/c.py",
                "pkg/a.py > pkg/d.py",
                "pkg/a.py > pkg/sub/e.py",
                "src/main.rs > src/ai.rs",
                "src/main.rs > src/app/map.rs",
                "src/main.rs > src/app/theme.rs",
            ]
        );
    }

    #[test]
    fn files_that_only_name_what_they_use() {
        let got = trace(&[
            ("Player.cs", "public class Player { Weapon held; Twice t; }"),
            ("Weapon.cs", "class Weapon {}"),
            ("A.cs", "class Twice {}"),
            ("B.cs", "class Twice {}"),
            ("app/src/main/java/com/me/Main.java", "import com.me.tools.Clock;"),
            ("app/src/main/java/com/me/tools/Clock.java", "class Clock {}"),
            ("game.gd", "var p = preload(\"res://player.gd\")"),
            ("player.gd", ""),
        ]);
        assert_eq!(
            got,
            [
                "Player.cs > Weapon.cs",
                "app/src/main/java/com/me/Main.java > app/src/main/java/com/me/tools/Clock.java",
                "game.gd > player.gd",
            ]
        );
    }
}
