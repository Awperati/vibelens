//! Which programming languages VibeLens can read, and which files belong to them.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    GdScript,
    CSharp,
    JavaScript,
    TypeScript,
    Tsx,
    Python,
    Lua,
    Rust,
    Cpp,
    /// A web page. Only the JavaScript inside its `<script>` tags is read.
    Html,
    /// Any other language, by name. It is split up by its layout, and an AI finds the words.
    Other(&'static str),
}

impl Lang {
    pub fn from_path(path: &Path) -> Option<Self> {
        match path.file_name()?.to_str()? {
            "Dockerfile" | "Containerfile" => return Some(Lang::Other("Dockerfile")),
            "Makefile" | "makefile" => return Some(Lang::Other("Makefile")),
            "CMakeLists.txt" => return Some(Lang::Other("CMake")),
            "Gemfile" | "Rakefile" => return Some(Lang::Other("Ruby")),
            _ => {}
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "gd" => Lang::GdScript,
            "cs" => Lang::CSharp,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "py" | "pyw" => Lang::Python,
            "lua" | "luau" => Lang::Lua,
            "rs" => Lang::Rust,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "ino" => Lang::Cpp,
            "html" | "htm" => Lang::Html,
            other => Lang::Other(other_language(other)?),
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Lang::GdScript => "GDScript",
            Lang::CSharp => "C#",
            Lang::JavaScript => "JavaScript",
            Lang::TypeScript | Lang::Tsx => "TypeScript",
            Lang::Python => "Python",
            Lang::Lua => "Lua",
            Lang::Rust => "Rust",
            Lang::Cpp => "C++",
            Lang::Html => "HTML",
            Lang::Other(name) => name,
        }
    }

    pub fn grammar(self) -> Option<tree_sitter::Language> {
        Some(match self {
            Lang::Other(_) => return None,
            Lang::GdScript => tree_sitter_gdscript::LANGUAGE.into(),
            Lang::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Lang::JavaScript | Lang::Html => tree_sitter_javascript::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::Lua => tree_sitter_lua::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        })
    }
}

/// Languages without a grammar here, by the ending of their files.
fn other_language(ending: &str) -> Option<&'static str> {
    Some(match ending {
        "kt" | "kts" => "Kotlin",
        "java" => "Java",
        "swift" => "Swift",
        "go" => "Go",
        "rb" | "rake" => "Ruby",
        "php" => "PHP",
        "dart" => "Dart",
        "sh" | "bash" | "zsh" | "fish" => "Shell",
        "ps1" | "psm1" => "PowerShell",
        "bat" | "cmd" => "Batch",
        "sql" => "SQL",
        "css" | "scss" | "less" => "CSS",
        "vue" => "Vue",
        "svelte" => "Svelte",
        "astro" => "Astro",
        "scala" => "Scala",
        "groovy" | "gradle" => "Groovy",
        "ex" | "exs" => "Elixir",
        "erl" => "Erlang",
        "hs" => "Haskell",
        "clj" | "cljs" => "Clojure",
        "r" => "R",
        "jl" => "Julia",
        "pl" | "pm" => "Perl",
        "m" | "mm" => "Objective-C",
        "vb" => "Visual Basic",
        "fs" => "F#",
        "pas" => "Pascal",
        "asm" | "s" => "Assembly",
        "zig" => "Zig",
        "nim" => "Nim",
        "sol" => "Solidity",
        "proto" => "Protocol Buffers",
        "graphql" | "gql" => "GraphQL",
        "tf" => "Terraform",
        "cmake" => "CMake",
        "gdshader" | "shader" | "hlsl" | "glsl" | "wgsl" => "Shader",
        _ => return None,
    })
}

/// Files worth showing even though VibeLens cannot put them into words.
pub fn is_text(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Lang::from_path(path).is_some()
        || matches!(
            ext.as_str(),
            "json" | "toml" | "yaml" | "yml" | "md" | "txt" | "xml" | "ini" | "cfg" | "tscn" | "tres" | "godot" | "csv"
        )
}
