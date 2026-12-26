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

/// Every block with its name, for languages that are only split up by their layout.
fn blocks(file: &str, source: &str) -> Vec<String> {
    let r = reader::read(source, Lang::from_path(Path::new(file)).unwrap());
    r.flat()
        .iter()
        .filter_map(|(d, s)| {
            Some(format!("{}{:?} {} {}-{}", "  ".repeat(*d), s.kind, s.name.as_ref()?, s.start, s.end))
        })
        .collect()
}

const KOTLIN: &str = "package a.b\n\n// Shows the cart.\n@Composable\nfun CartScreen(\n    cart: Cart,\n) {\n    if (cart.isEmpty()) {\n        Text(\"Empty\")\n    } else {\n        cart.items.forEach { item ->\n            Row(item)\n        }\n    }\n}\n\nclass Cart(val items: List<Item>) {\n    fun total(): Int = items.sumOf { it.price }\n}\n";
const GO: &str = "package main\n\nfunc (s *Server) Start(port int) error {\n\tif port == 0 {\n\t\treturn errNoPort\n\t}\n\treturn s.listen(port)\n}\n\ntype Server struct {\n\tname string\n}\n";
const JAVA: &str = "import java.util.List;\n\npublic class Main\n{\n    /* Says hello. */\n    public static void main(String[] args)\n    {\n        greet(\"you\");\n    }\n\n    private void greet(String who) {\n        System.out.println(who);\n    }\n}\n";
const RUBY: &str = "class User < Base\n  def rename(to)\n    return if to.empty?\n    @name = to\n  end\nend\n";
const CSS: &str = "/* Buttons */\n.send,\n.save {\n  color: red;\n  margin: 0;\n}\n@media (max-width: 600px) {\n  .save {\n    width: 100%;\n  }\n}\n";
const SHELL: &str = "#!/bin/sh\nset -e\nbackup() {\n  cp a b\n}\nif [ -f a ]; then\n  backup\nfi\n";

#[test]
fn other_languages_are_split_into_blocks() {
    assert_eq!(blocks("a.kt", KOTLIN), ["Recipe CartScreen 4-15", "Blueprint Cart 17-19", "  Recipe total 18-18"]);
    assert_eq!(blocks("a.go", GO), ["Recipe Start 3-8", "Blueprint Server 10-12"]);
    assert_eq!(blocks("a.java", JAVA), ["Blueprint Main 3-14", "  Recipe main 6-9", "  Recipe greet 11-13"]);
    assert_eq!(blocks("a.rb", RUBY), ["Blueprint User 1-6", "  Recipe rename 2-5"]);
    assert_eq!(blocks("a.sh", SHELL), ["Recipe backup 3-5"]);
    let (text, _) = read("a.css", CSS);
    assert_eq!(
        text,
        "Buttons\nNot in words yet: .save {\nNot in words yet: @media (max-width: 600px) {\n  Not in words yet: .save {\n"
    );
    let (text, _) = read("a.html", "<html>\n<body>\n  <p>Zebra</p>\n</body>\n</html>\n");
    assert!(text.contains("Zebra"), "{text}");
}

#[test]
fn both_sides_of_a_choice_are_steps() {
    let (text, _) = read("a.kt", KOTLIN);
    assert!(
        text.contains("  Not in words yet: if (cart.isEmpty()) {\n    Not in words yet: Text(\"Empty\")\n"),
        "{text}"
    );
    assert!(
        text.contains("  Not in words yet: } else {\n    Not in words yet: cart.items.forEach { item ->\n"),
        "{text}"
    );
}

#[test]
fn any_layout_keeps_steps_inside_their_block() {
    fn check(list: &[reader::Segment], from: usize, to: usize, source: &str) {
        let mut at = from;
        for s in list {
            assert!(s.bytes.start >= at && s.bytes.end <= to && s.bytes.start < s.bytes.end, "{s:?}");
            assert!(source.get(s.bytes.clone()).is_some(), "{s:?}");
            assert_eq!(s.start, source[..s.bytes.start].matches('\n').count() + 1, "{s:?}");
            assert_eq!(s.end, source[..s.bytes.end].matches('\n').count() + 1, "{s:?}");
            check(&s.children, s.bytes.start, s.bytes.end, source);
            at = s.bytes.end;
        }
    }
    for (file, whole) in
        [("a.kt", KOTLIN), ("a.go", GO), ("a.java", JAVA), ("a.rb", RUBY), ("a.css", CSS), ("a.sh", SHELL)]
    {
        let lang = Lang::from_path(Path::new(file)).unwrap();
        for text in [whole.to_string(), whole.replace('\n', "\r\n"), whole.replace("a", "é")] {
            for end in (0..=text.len()).filter(|e| text.is_char_boundary(*e)) {
                check(&reader::read(&text[..end], lang).segments, 0, end, &text[..end]);
                reader::tokens(&text[..end], Some(lang));
            }
        }
    }
}

/// Sentences that once said something untrue or left something out.
#[test]
fn nothing_important_is_left_out() {
    let nots = format!("if ({}x) {{ go(); }}", "!".repeat(60));
    let ands = format!("if ({}) {{ go(); }}", vec!["a"; 20_000].join(" && "));
    for (file, code, wanted) in [
        ("a.js", "sleep(500);", &["Wait 500 milliseconds"][..]),
        ("a.py", "import time\ntime.sleep(5)", &["Wait 5 seconds"]),
        ("a.cs", "class A { void F() { var s = $\"Score: {score:F2} pts\"; } }", &["Score: ", "score", " pts"]),
        ("a.cpp", "void f() { if (c == '\"') { g(); } }", &["c is “\"”"]),
        ("a.py", "x = \"#\"\ny = ''\nz = \"it's\"", &["“#”", "empty text", "“it's”"]),
        ("a.rs", "fn f() { let s = r#\"a \"b\"\"#; }", &["“a \"b\"”"]),
        ("a.js", "x = a ^ b;", &["a ^ b"]),
        ("a.lua", "x = a ^ b", &["to the power of"]),
        ("a.cs", "class A { void F() { x = grid[row, col]; } }", &["item row and col of grid"]),
        ("a.py", "x = q[a, b]", &["item a and b of q"]),
        ("a.py", "for a in b:\n    c()\nelse:\n    danger()", &["nothing stopped it early", "danger"]),
        ("a.py", "while a:\n    c()\nelse:\n    danger()", &["nothing stopped it early", "danger"]),
        ("a.rs", "fn f() { let Some(x) = y else { danger(); return; }; }", &["does not fit", "danger"]),
        (
            "a.cs",
            "class A { int H { get { return h; } set { h = value; Danger(); } } }",
            &["is read", "is changed", "danger"],
        ),
        ("a.gd", "var h: int = 5:\n\tset(value):\n\t\th = value\n\t\tdanger()\n", &["is changed", "danger"]),
        (
            "a.py",
            "if __name__ == '__main__':\n    a()\nelse:\n    danger()",
            &["started directly", "Otherwise", "danger"],
        ),
        ("a.js", "const o = { jump() { this.y -= 5 }, x: 1 };", &["details (jump and x: 1)", "Lower y by 5"]),
        ("a.js", "switch (x) { case 1: a(); case 2: b(); break; }", &["go on with the next case"]),
        (
            "a.cs",
            "class A { void F() { h.OnDeath += Die; h.OnDeath -= Die; } void Die() {} }",
            &["on death happens, do die", "No longer"],
        ),
        ("a.py", "z = [x for row in g for x in row if x if x > 3]", &["each x in row", "x is more than 3", "x is on"]),
        ("a.py", "with open(a) as f, open(b) as g:\n    pass", &["called f", "called g"]),
        ("a.rs", "fn f() { println!(\"He said \\\"{}\\\"\", n); }", &["He said \"n\""]),
        ("a.cpp", "#if 0\nint secret;\n#else\nint b;\n#endif", &["switched off", "Remember b"]),
        ("a.js", "process.exit(1); console.clear(); x = 0XFF;", &["End the program", "Empty the log", "0XFF"]),
        ("a.js", nots.as_str(), &["go"]),
        ("a.js", ands.as_str(), &["go"]),
    ] {
        let text = read(file, code).0.replace(['‘', '’'], "");
        for w in wanted {
            assert!(
                text.to_lowercase().contains(&w.to_lowercase()),
                "{w:?} is missing for {file} {:.80}:\n{text:.600}",
                code
            );
        }
        assert!(!text.contains("secret"), "{text}");
    }
    let (once, _) = read("a.js", "switch (x) { case 1: a(); break; case 2: return; default: c(); }");
    assert!(!once.contains("next case"), "{once}");
}

#[test]
fn signs_in_code_are_not_taken_for_comments() {
    let (text, _) = read(
        "A.java",
        "class A {\n    int[][] D = {\n        {-1, 0},\n        {1, 0}\n    };\n    void go() {\n        run();\n    }\n}\n",
    );
    assert!(text.contains("go"), "{text}");
    let colours = reader::tokens("cp build/* out\necho hi # note\n", Some(Lang::Other("Shell")));
    assert_eq!(colours.iter().filter(|(_, t)| *t == reader::Token::Comment).count(), 1);
    let long = "a{color:red}".repeat(60_000);
    let start = std::time::Instant::now();
    reader::tokens(&long, Some(Lang::Other("CSS")));
    assert!(start.elapsed().as_secs() < 3);
}
