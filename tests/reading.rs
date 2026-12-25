//! Whole files in, plain sentences out.

use std::path::Path;
use vibelens::{lang::Lang, reader, words};

fn read(file: &str, source: &str) -> (String, usize) {
    let r = reader::read(source, Lang::from_path(Path::new(file)).unwrap());
    let book = words::english();
    let lines =
        r.flat().iter().map(|(d, s)| format!("{}{}\n", "  ".repeat(*d), words::quoted(&book.say(&s.phrase)))).collect();
    (lines, r.unknown)
}

/// Set VIBELENS_BLESS=1 to accept new wording.
#[test]
fn samples_read_as_before() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/samples");
    let mut seen = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_some_and(|x| x == "txt") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let (now, unknown) = read(&name, &std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n"));
        assert_eq!(unknown, 0, "{name} has parts without words");
        let kept = dir.join(format!("{name}.txt"));
        if std::env::var_os("VIBELENS_BLESS").is_some() {
            std::fs::write(&kept, &now).unwrap();
        }
        assert_eq!(now, std::fs::read_to_string(&kept).unwrap().replace("\r\n", "\n"), "{name}");
        seen += 1;
    }
    assert_eq!(seen, 8);
}

#[test]
fn scripts_inside_a_web_page_are_read() {
    let page = "<html><body><p>Zebra</p>\n<script>\nlet score = 0;\n</script></body></html>\n";
    let (text, _) = read("index.html", page);
    assert!(text.contains("score"), "{text}");
    assert!(!text.contains("Zebra"), "{text}");
}

#[test]
fn unfinished_code_never_crashes() {
    for (file, whole) in [
        ("a.gd", include_str!("samples/player.gd")),
        ("a.cs", include_str!("samples/Enemy.cs")),
        ("a.js", include_str!("samples/game.js")),
        ("a.py", include_str!("samples/main.py")),
        ("a.lua", include_str!("samples/main.lua")),
        ("a.rs", include_str!("samples/ship.rs")),
        ("a.cpp", include_str!("samples/Ball.cpp")),
    ] {
        for end in (0..whole.len()).step_by(37).filter(|e| whole.is_char_boundary(*e)) {
            read(file, &whole[..end]);
        }
    }
}
