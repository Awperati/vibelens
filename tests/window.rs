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
            let mut wants_models = false;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                wants_models |= line.starts_with("GET /v1/models");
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
            } else if question.contains("Sort everything into") {
                let topic = |n: &str, p: &str| serde_json::json!({ "name": n, "say": "What it does.", "paths": [p] });
                format!("{}\n{}", topic("The hero", "player"), topic("Treasure", "coin"))
            } else if question.contains("Give each one a short name") {
                let files = question.lines().filter_map(|l| l.split_once(": ").filter(|(_, f)| f.ends_with(".gd")));
                files.map(|(i, f)| format!("{{\"id\":{i},\"name\":\"About the {}\"}}\n", &f[..f.len() - 3])).collect()
            } else {
                let ids =
                    question.lines().filter_map(|l| l.strip_prefix("- id ")?.split(':').next()?.parse::<u32>().ok());
                ids.map(|i| format!("{{\"id\":{i},\"title\":\"Part {i}\",\"say\":\"Plain words for part {i}.\"}}\n"))
                    .collect()
            };
            let reply = if wants_models {
                let mut all: Vec<_> = (1..=40).map(|i| serde_json::json!({ "id": format!("model-{i:02}") })).collect();
                all.push(serde_json::json!({ "id": "pretend" }));
                serde_json::json!({ "data": all }).to_string()
            } else {
                serde_json::json!({ "choices": [{ "message": { "content": answer } }] }).to_string()
            };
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
    std::fs::write(game.join("coin.gd"), "var hero = preload(\"res://player.gd\")\n").unwrap();
    std::fs::write(game.join("start.gd"), "var a = preload(\"res://coin.gd\")\n").unwrap();
    // SAFETY: this is the only test in this program and no other thread has started yet.
    unsafe { std::env::set_var("VIBELENS_CONFIG", home.path().join("config")) };
    vibelens::settings::change(|s| s.prefs_mut().language = "en".into()).unwrap();
    let address = pretend_ai();

    let folder = game.clone();
    let mut window = Harness::builder().with_size([1240.0, 820.0]);
    if std::env::var_os("VIBELENS_SHOTS").is_some() {
        // The ribbon is drawn by the graphics card, which not every computer that runs tests has.
        window = window.wgpu();
    }
    let mut h = window.build_eframe(move |cc| App::new(cc, Some(folder)));
    h.run_steps(3);
    see(&mut h, "OpenRouter");
    picture(&mut h, "1-choose");

    click(&mut h, "OpenRouter");
    see(&mut h, "Connect");
    picture(&mut h, "2-openrouter");
    click(&mut h, "Back");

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
    picture(&mut h, "3-address");
    // The model comes from a list. Typing only makes a long list shorter.
    h.get_all_by_role(Role::ComboBox).last().unwrap().click();
    see(&mut h, "model-01");
    let tall = h.get_by_label("model-08").rect();
    assert!(h.get_by_role(Role::ScrollBar).rect().bottom() > tall.bottom(), "the list is too short to be useful");
    picture(&mut h, "3-models");
    h.event(egui::Event::Text("PRET".into()));
    until(&mut h, "a shorter list", |h| h.query_by_label("model-01").is_none());
    picture(&mut h, "3-models-found");
    click(&mut h, "pretend");
    until(&mut h, "the list closed", |h| h.query_by_label("Search the list").is_none());
    picture(&mut h, "3-model-chosen");
    click(&mut h, "Use this AI");
    // Choosing an AI leads straight into the app. An account is only offered to who asks for one.
    // The project opens as a map: topics from the AI, plain names, and what is connected.
    see(&mut h, "About the player");
    see(&mut h, "Treasure");
    see(&mut h, "Everything else");
    picture(&mut h, "4-map");
    // The list on the left has the same names, so the last one is on the map.
    h.get_all_by_label("About the coin (coin.gd)").last().unwrap().click();
    see(&mut h, "Used by");
    picture(&mut h, "4-map-file");
    click(&mut h, "Plain names");
    until(&mut h, "the real names", |h| h.query_all_by_label("coin.gd").next().is_some());
    picture(&mut h, "4-real-names");
    click(&mut h, "Plain names");
    see(&mut h, "Treasure");
    assert!(h.query_by_label("Go on without an account").is_none());
    click(&mut h, "Sign in");
    see(&mut h, "Go on without an account");
    picture(&mut h, "4-account");
    click(&mut h, "Back");
    see(&mut h, "Treasure");

    // Back goes one step out: from a file to the topic, to the whole map, to other projects.
    picture(&mut h, "4-calm");
    click(&mut h, "Graphics");
    picture(&mut h, "4-graphics");
    click(&mut h, "Quality");
    h.run_steps(20);
    assert!(vibelens::settings::load().unwrap().prefs().quality);
    picture(&mut h, "4-glow");
    // Everything floats, so a file may be in front of the middle of its topic just now.
    h.get_all_by_label("Treasure").last().unwrap().click_accesskit();
    see(&mut h, "Connected to");
    h.run_steps(20);
    picture(&mut h, "4-glow-near");
    h.get_all_by_label("About the coin (coin.gd)").last().unwrap().click();
    click(&mut h, "Read it");
    picture(&mut h, "4-zoom-a");
    h.run_steps(1);
    picture(&mut h, "4-zoom-b");
    see(&mut h, "Open all steps");
    click(&mut h, "Back");
    picture(&mut h, "4-zoom-out");
    until(&mut h, "the topic again", |h| h.query_by_label("Read it").is_some());
    assert!(h.query_by_label("Open all steps").is_none());
    click(&mut h, "Back");
    until(&mut h, "the whole map", |h| h.query_by_label("Read it").is_none());
    h.run_steps(20);
    picture(&mut h, "4-whole-again");
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowLeft);
    see(&mut h, "Search GitHub and GitLab");
    click(&mut h, "Back");
    see(&mut h, "Treasure");

    // Opening a file is all it takes to have it translated.
    h.get_all_by_label("About the player (player.gd)").next().unwrap().click();
    h.run_steps(3);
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

    // Another project is one press on this one's name away.
    click(&mut h, "game");
    see(&mut h, "Search GitHub and GitLab");
    picture(&mut h, "9-other-project");
    click(&mut h, "Update by itself");
    assert!(vibelens::settings::load().unwrap().no_updates);
    click(&mut h, "Update by itself");
    assert!(!vibelens::settings::load().unwrap().no_updates);
    click(&mut h, "Performance");
    assert!(!vibelens::settings::load().unwrap().prefs().quality);
    picture(&mut h, "9-other-calm");
    click(&mut h, "Back");

    click(&mut h, "Side by side");
    picture(&mut h, "9-both");
    h.get_by_label("Light or dark").click();
    click(&mut h, "Words");
    picture(&mut h, "10-light");
    click(&mut h, "Connect an AI app");
    see(&mut h, "claude mcp add vibelens");
    picture(&mut h, "11-connect");
}
