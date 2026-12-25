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
}

impl Lang {
    pub fn from_path(path: &Path) -> Option<Self> {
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
            _ => return None,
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
        }
    }

    pub fn grammar(self) -> tree_sitter::Language {
        match self {
            Lang::GdScript => tree_sitter_gdscript::LANGUAGE.into(),
            Lang::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
            Lang::JavaScript | Lang::Html => tree_sitter_javascript::LANGUAGE.into(),
            Lang::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::Lua => tree_sitter_lua::LANGUAGE.into(),
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Cpp => tree_sitter_cpp::LANGUAGE.into(),
        }
    }
}

/// Files worth showing even though VibeLens cannot put them into words.
pub fn is_text(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    Lang::from_path(path).is_some()
        || matches!(
            ext.as_str(),
            "json"
                | "toml"
                | "yaml"
                | "yml"
                | "md"
                | "txt"
                | "css"
                | "xml"
                | "ini"
                | "cfg"
                | "tscn"
                | "tres"
                | "godot"
                | "gdshader"
                | "shader"
                | "hlsl"
                | "glsl"
                | "wgsl"
                | "csv"
                | "java"
                | "kt"
                | "swift"
                | "go"
                | "rb"
                | "php"
                | "sh"
        )
}
