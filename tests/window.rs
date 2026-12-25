//! Walks through the window the way a new person would, with a pretend AI.
//!
//! Set VIBELENS_SHOTS to a folder to also get a picture of each step.

use eframe::egui::{self, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use vibelens::app::App;

/// Answers every question the way a well-behaved model would.
fn pretend_ai() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            let question = body["messages"].as_array().and_then(|m| m.last()).and_then(|m| m["content"].as_str());
            let question = question.unwrap_or("").to_string();
            let answer = if question.contains("What they want:") {
                let part = question.split("<part>\n").nth(1).and_then(|x| x.split("\n</part>").next()).unwrap_or("");
                let code = part.replace("lives -= 1", "lives -= 2");
                serde_json::json!({ "reply": "Hits now cost two lives.", "code": code }).to_string()
            } else {
                let ids =
                    question.lines().filter_map(|l| l.strip_prefix("- id ")?.split(':').next()?.parse::<u32>().ok());
                ids.map(|i| format!("{{\"id\":{i},\"title\":\"Part {i}\",\"say\":\"Plain words for part {i}.\"}}\n"))
                    .collect()
            };
            let reply = serde_json::json!({ "choices": [{ "message": { "content": answer } }] }).to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    address
}

fn until(h: &mut Harness<App>, what: &str, done: impl Fn(&Harness<App>) -> bool) {
    let start = Instant::now();
    loop {
        h.run_steps(2);
        if done(h) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
    h.run_steps(3);
}

fn see(h: &mut Harness<App>, label: &str) {
    until(h, label, |h| h.query_all_by_label_contains(label).next().is_some());
}

fn click(h: &mut Harness<App>, label: &str) {
    see(h, label);
    h.get_all_by_label(label).next().unwrap_or_else(|| panic!("no {label}")).click();
    h.run_steps(3);
}

fn picture(h: &mut Harness<App>, name: &str) {
    if let Some(dir) = std::env::var_os("VIBELENS_SHOTS") {
        h.render().unwrap().save(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn from_first_launch_to_an_accepted_change() {
    let home = tempfile::tempdir().unwrap();
    let game = home.path().join("game");
    std::fs::create_dir(&game).unwrap();
    std::fs::write(game.join("player.gd"), include_str!("../examples/coin-catcher/player.gd")).unwrap();
    // SAFETY: this is the only test in this program and no other thread has started yet.
    unsafe { std::env::set_var("VIBELENS_CONFIG", home.path().join("config")) };
    vibelens::settings::change(|s| s.prefs_mut().language = "en".into()).unwrap();
    let address = pretend_ai();

    let folder = game.clone();
    let mut h =
        Harness::builder().with_size([1240.0, 820.0]).build_eframe(move |cc| App::new(&cc.egui_ctx, Some(folder)));
    h.run_steps(3);
    see(&mut h, "OpenRouter");
    picture(&mut h, "1-choose");

    click(&mut h, "OpenRouter");
    see(&mut h, "Connect");
    picture(&mut h, "2-openrouter");
    click(&mut h, "‹ Back");

    // Any service with an address can be used, which is how the pretend AI comes in.
    click(&mut h, "Something else");
    h.get_by_label("Another service").scroll_to_me();
    h.run_steps(3);
    click(&mut h, "Another service");
    see(&mut h, "Address");
    h.get_all_by_role(Role::TextInput).next().unwrap().focus();
    h.run_steps(2);
    h.event(egui::Event::Text(address));
    h.run_steps(2);
    h.get_all_by_role(Role::TextInput).last().unwrap().focus();
    h.run_steps(2);
    h.event(egui::Event::Text("pretend".into()));
    h.run_steps(2);
    picture(&mut h, "3-address");
    click(&mut h, "Use this AI");
    see(&mut h, "Go on without an account");
    picture(&mut h, "4-account");
    click(&mut h, "Go on without an account");

    // Opening a file is all it takes to have it translated.
    click(&mut h, "player.gd");
    picture(&mut h, "5-simple");
    see(&mut h, "Translated by");
    see(&mut h, "Plain words for part 0.");
    picture(&mut h, "6-translated");
    let words = std::fs::read_to_string(game.join(".vibelens/words-en.json")).unwrap();
    assert!(words.contains("Plain words for part 1."));

    // Flag the line that takes a life, ask for a change, and take it.
    let source = include_str!("../examples/coin-catcher/player.gd");
    let line = source.lines().position(|l| l.contains("lives -= 1")).unwrap() + 1;
    click(&mut h, "Open all steps");
    picture(&mut h, "7-open");
    let project = vibelens::store::Project::open(&game).unwrap();
    h.get_by_label("Find in this file").focus();
    h.run_steps(2);
    h.event(egui::Event::Text("lives -= 1".into()));
    let row = "Part 34";
    click(&mut h, row);
    picture(&mut h, "7-found");
    click(&mut h, "Flag this");
    let flag = project.flags().unwrap().pop().unwrap();
    assert_eq!((flag.start, flag.end, flag.code.as_str()), (line, line, "lives -= 1"));
    until(&mut h, "the flag card", |h| h.query_by_role(Role::MultilineTextInput).is_some());
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.event(egui::Event::Text("Getting hit should cost two lives".into()));
    h.run_steps(2);
    picture(&mut h, "7-flag");
    h.get_all_by_label_contains("Ask ").next().unwrap().click();
    see(&mut h, "Use this change");
    picture(&mut h, "8-proposal");
    click(&mut h, "Use this change");
    until(&mut h, "the file changed", |_| project.read("player.gd").unwrap().contains("lives -= 2"));
    let done = project.flags().unwrap().into_iter().find(|f| f.id == flag.id).unwrap();
    assert_eq!(done.status, vibelens::store::Status::Done);
    assert_eq!(project.read("player.gd").unwrap(), source.replace("lives -= 1", "lives -= 2"));

    click(&mut h, "Side by side");
    picture(&mut h, "9-both");
    h.get_by_label("Light or dark").click();
    click(&mut h, "Words");
    picture(&mut h, "10-light");
    click(&mut h, "Connect an AI app");
    see(&mut h, "claude mcp add vibelens");
    picture(&mut h, "11-connect");
}
