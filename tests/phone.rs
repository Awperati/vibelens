//! A phone and a computer on one machine: linking, reading, a wish, a change, and being removed.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};
use vibelens::ai::{Ai, Kind, Way};
use vibelens::phone::{Host, State};
use vibelens::settings;
use vibelens_phone::{Local, Reach};

/// Translates every part it is asked about and makes hits cost two lives.
fn pretend_ai() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) <= 2 {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            let messages = body["messages"].as_array().cloned().unwrap_or_default();
            let question = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            let answer = if question.contains("What they want:") {
                json!({ "reply": "Hits now cost two lives.", "code": "lives -= 2" }).to_string()
            } else {
                let ids =
                    question.lines().filter_map(|l| l.strip_prefix("- id ")?.split(':').next()?.parse::<u32>().ok());
                ids.map(|i| format!("{{\"id\":{i},\"title\":\"Part {i}\",\"say\":\"Words {i}.\"}}\n")).collect()
            };
            let reply = json!({ "choices": [{ "message": { "content": answer } }] }).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    address
}

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(x) = look() {
            return x;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn ask(phone: &Local, q: Value) -> Value {
    serde_json::from_str(&phone.ask(&q.to_string())).unwrap()
}

#[test]
fn a_phone_links_reads_and_changes_the_game() {
    let home = tempfile::tempdir().unwrap();
    let game = home.path().join("game");
    std::fs::create_dir(&game).unwrap();
    std::fs::write(game.join("player.gd"), "var lives = 3\n\nfunc hit():\n\tlives -= 1\n").unwrap();
    std::fs::write(game.join(".env"), "SECRET=1").unwrap();
    std::fs::write(home.path().join("outside.py"), "x = 1").unwrap();
    // SAFETY: this is the only test in this program and no other thread has started yet.
    unsafe { std::env::set_var("VIBELENS_CONFIG", home.path().join("config")) };
    let mut ai = Ai::new(Kind::Other, Way::Key);
    ai.address = pretend_ai();
    ai.model = "pretend".into();
    settings::change(|s| {
        s.prefs_mut().language = "en".into();
        s.prefs_mut().ai = Some(ai);
    })
    .unwrap();

    let host = Host::new(Reach::ThisComputer, || {});
    assert!(!Host::is_on(), "phones must be off until someone switches them on");
    host.switch_on();
    until("the computer is ready", || (host.state() == State::Ready).then_some(()));
    let phone = |name: &str| {
        let folder = home.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        let mut p = Local::new(&folder, Reach::ThisComputer).unwrap();
        p.shortcut = host.address();
        p
    };
    let mine = phone("mine");

    // A code works once, and not after its window was closed.
    let closed = host.invite().unwrap().text();
    host.close_invite();
    assert_eq!(ask(&mine, json!({ "op": "link", "code": closed, "name": "Mine" }))["problem"], "old_code");
    let code = host.invite().unwrap().text();
    let linked = ask(&mine, json!({ "op": "link", "code": code, "name": "Mine" }));
    assert!(linked["problem"].is_null(), "{linked}");
    assert_eq!(Host::phones().iter().map(|p| p.name.clone()).collect::<Vec<_>>(), ["Mine"]);
    let stranger = phone("stranger");
    assert_eq!(ask(&stranger, json!({ "op": "link", "code": code, "name": "Stranger" }))["problem"], "old_code");

    assert_eq!(ask(&mine, json!({ "op": "home" }))["problem"], "no_folder");
    host.set_folder(&game);
    let seen = ask(&mine, json!({ "op": "home", "seen": "" }));
    assert_eq!((seen["project"].as_str(), seen["files"][0]["file"].as_str()), (Some("game"), Some("player.gd")));
    assert_eq!(seen["files"].as_array().unwrap().len(), 1);
    assert_eq!(ask(&mine, json!({ "op": "home", "seen": seen["stamp"] })), json!({ "same": true }));

    // Only files of the open game that VibeLens would show.
    for secret in [".env", "../outside.py", "/etc/hostname", ".vibelens/flags.json"] {
        let a = ask(&mine, json!({ "op": "read", "file": secret }));
        assert!(a["code"].is_null() && a["items"].is_null(), "{secret}: {a}");
    }

    // Opening a file is all it takes to have it translated.
    let first = ask(&mine, json!({ "op": "read", "file": "player.gd" }));
    assert!(first["busy"] == true && first["items"][0]["parts"].is_array(), "{first}");
    let page = until("the translation", || {
        let a = ask(&mine, json!({ "op": "read", "file": "player.gd" }));
        (a["busy"] == false).then_some(a)
    });
    assert_eq!((page["title"].as_str(), page["items"][0]["say"].as_str()), (Some("Part 0"), Some("Words 1.")));
    let step = page["items"].as_array().unwrap().last().unwrap().clone();
    let code = ask(&mine, json!({ "op": "code", "file": "player.gd", "key": step["key"] }));
    assert_eq!(code["code"], "lives -= 1");

    // Asking the same question twice, as after a lost answer, makes one flag.
    let wish = json!({ "op": "flag", "once": "abc", "file": "player.gd", "key": step["key"], "wish": "Two lives", "then": "ask" });
    assert_eq!(ask(&mine, wish.clone()), ask(&mine, wish));
    let flag = until("the suggestion", || {
        let a = ask(&mine, json!({ "op": "flags" }));
        assert_eq!(a["flags"].as_array().unwrap().len(), 1);
        (a["flags"][0]["status"] == "ui_proposed").then(|| a["flags"][0].clone())
    });
    assert_eq!((flag["code"].as_str(), flag["words"].as_str()), (Some("lives -= 2"), Some("Part 3")));
    assert_ne!(flag["before"], flag["after"]);
    let untouched = std::fs::read_to_string(game.join("player.gd")).unwrap();
    assert!(untouched.contains("lives -= 1"), "nothing may change before the person says so");
    assert_eq!(ask(&mine, json!({ "op": "accept", "id": flag["id"] })), json!({ "ok": true }));
    let changed = std::fs::read_to_string(game.join("player.gd")).unwrap();
    assert_eq!(changed, "var lives = 3\n\nfunc hit():\n\tlives -= 2\n");
    assert_eq!(ask(&mine, json!({ "op": "accept", "id": flag["id"] }))["problem"], "lost");

    // A removed phone is out at once, even though it is still connected.
    host.forget(Host::phones()[0].id).unwrap();
    assert_eq!(ask(&mine, json!({ "op": "home" }))["problem"], "removed");
    assert_eq!(ask(&mine, json!({ "op": "start" }))["linked"], false);

    host.switch_off().unwrap();
    assert!(!Host::is_on() && host.invite().is_none());
}
