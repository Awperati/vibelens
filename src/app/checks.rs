//! What the window must never do: lose someone's work, or show an answer where it does not belong.

use super::*;
use crate::ai::{Kind, Way};
use crate::store::Status;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Mutex;

const LONG: &str = "def one():\n    a = 1\n    b = 2\n    c = 3\n    d = 4\n    e = 5\n\ndef two():\n    a = 1\n    b = 2\n    c = 3\n\ndef three():\n    x = 1\n    y = 2\n    z = 3\n    w = 4\n    q = 5\n";

/// An AI that answers after a while, or fails.
#[derive(Clone)]
struct Fake {
    fails: Arc<Mutex<(bool, u64)>>,
    ai: Ai,
}

impl Fake {
    fn new(model: &str, fails: bool, wait: u64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut ai = Ai::new(Kind::Other, Way::Key);
        ai.address = format!("http://{}/v1", listener.local_addr().unwrap());
        ai.model = model.into();
        let fake = Self { fails: Arc::new(Mutex::new((fails, wait))), ai };
        let me = fake.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let me = me.clone();
                std::thread::spawn(move || me.answer(stream));
            }
        });
        fake
    }

    fn answer(&self, mut stream: std::net::TcpStream) {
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
        let question = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
        let (fails, wait) = *self.fails.lock().unwrap();
        std::thread::sleep(Duration::from_millis(wait));
        let ids = question.lines().filter_map(|l| l.strip_prefix("- id ")?.split(':').next()?.parse::<u32>().ok());
        let answer: String = ids.map(|i| format!("{{\"id\":{i},\"say\":\"Plain words for part {i}.\"}}\n")).collect();
        let (status, reply) = if fails {
            ("500 No", serde_json::json!({ "error": { "message": "out of credit" } }))
        } else {
            ("200 OK", serde_json::json!({ "choices": [{ "message": { "content": answer } }] }))
        };
        let reply = reply.to_string();
        let head = "content-type: application/json\r\nconnection: close";
        let _ = write!(stream, "HTTP/1.1 {status}\r\n{head}\r\ncontent-length: {}\r\n\r\n{reply}", reply.len());
    }
}

struct Home(tempfile::TempDir);

impl Home {
    fn new(edit: impl FnOnce(&mut crate::settings::Prefs)) -> Self {
        let home = tempfile::tempdir().unwrap();
        settings::TEST_FOLDER.set(Some(home.path().join("config")));
        settings::change(|s| {
            let p = s.prefs_mut();
            (p.language, p.asked, p.dark, p.real_names) = ("en".into(), true, Some(true), true);
            edit(p);
        })
        .unwrap();
        Self(home)
    }

    fn project(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = self.0.path().join(name);
        for (f, text) in files {
            let f = root.join(f);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        root.canonicalize().unwrap()
    }
}

type Window = Harness<'static, App>;

fn window_of(folder: Option<PathBuf>, size: [f32; 2]) -> Window {
    let mut w = Harness::builder().with_size(size);
    if std::env::var_os("VIBELENS_SHOTS").is_some() {
        w = w.wgpu();
    }
    let mut h = w.build_eframe(move |cc| App::new(cc, folder));
    h.run_steps(4);
    h
}

fn open(folder: &Path, file: &str) -> Window {
    let mut h = window_of(Some(folder.into()), [1240.0, 820.0]);
    show(&mut h, file);
    h
}

fn show(h: &mut Window, file: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().open_file(&ctx, file);
    until(h, file, |h| !h.state().map.is_entering());
}

fn until(h: &mut Window, what: &str, done: impl Fn(&Window) -> bool) {
    let start = Instant::now();
    loop {
        h.run_steps(2);
        if done(h) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(30), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(15));
    }
    h.run_steps(3);
}

fn wait(h: &mut Window, ms: u64) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(ms) {
        h.run_steps(1);
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// Lets the window look at the disk now rather than in a moment.
fn look(h: &mut Window) {
    h.state_mut().checked_disk = Instant::now().checked_sub(CHECK_DISK * 2).unwrap();
    h.run_steps(3);
}

fn has(h: &Window, label: &str) -> bool {
    h.query_all_by_label_contains(label).next().is_some()
}

fn click(h: &mut Window, label: &str) {
    until(h, label, |h| h.query_all_by_label(label).next().is_some());
    h.get_all_by_label(label).next().unwrap().click();
    h.run_steps(3);
}

fn write(h: &mut Window, text: &str) {
    until(h, "a field", |h| h.query_by_role(Role::MultilineTextInput).is_some());
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.event(egui::Event::Text(text.into()));
    h.run_steps(3);
}

fn flag_first(h: &mut Window) -> u32 {
    let at = h.state().at.unwrap();
    h.state_mut().add_flag(at, 0);
    h.run_steps(4);
    h.state().flags.last().unwrap().id
}

fn wish(folder: &Path, id: u32) -> String {
    Project::open(folder).unwrap().flags().unwrap().into_iter().find(|f| f.id == id).unwrap().prompt
}

fn picture(h: &mut Window, name: &str) {
    if let Some(dir) = std::env::var_os("VIBELENS_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        h.render().unwrap().save(PathBuf::from(dir).join(format!("{name}.png"))).unwrap();
    }
}

const TWO: [(&str, &str); 2] = [("a.py", LONG), ("b.py", "x = 1\n")];

// ---------------------------------------------------------------- nothing gets lost

#[test]
fn a_file_changed_by_another_program_is_never_overwritten() {
    let home = Home::new(|_| {});
    let p = home.project("p", &TWO);
    let disk = || std::fs::read_to_string(p.join("a.py")).unwrap();
    let mut h = open(&p, "a.py");
    // Saving without edits, a moment after another program wrote the file.
    std::fs::write(p.join("a.py"), "# theirs\n").unwrap();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run_steps(2);
    assert_eq!(disk(), "# theirs\n");
    std::fs::write(p.join("a.py"), LONG).unwrap();
    look(&mut h);

    // With edits, the person is asked, in every view.
    click(&mut h, "Code");
    write(&mut h, "# mine\n");
    std::fs::write(p.join("a.py"), "x = 1\n").unwrap();
    click(&mut h, "Save");
    assert_eq!(disk(), "x = 1\n");
    assert!(has(&h, "changed by another program"));
    picture(&mut h, "clash");
    // The new one is shorter than what is on the screen.
    click(&mut h, "Words");
    click(&mut h, "Load the new version");
    assert_eq!(h.state().docs[0].text, "x = 1\n");

    click(&mut h, "Code");
    write(&mut h, "# mine\n");
    std::fs::write(p.join("a.py"), "x = 2\n").unwrap();
    look(&mut h);
    click(&mut h, "Keep mine");
    click(&mut h, "Save");
    assert!(disk().contains("# mine") && disk().contains("x = 1"));
}

#[test]
fn edits_to_a_deleted_file_can_be_saved() {
    let home = Home::new(|_| {});
    let p = home.project("p", &TWO);
    let mut h = open(&p, "a.py");
    click(&mut h, "Code");
    write(&mut h, "# mine\n");
    std::fs::remove_file(p.join("a.py")).unwrap();
    look(&mut h);
    click(&mut h, "Save");
    assert!(std::fs::read_to_string(p.join("a.py")).unwrap().contains("# mine"));
}

#[test]
fn a_wish_outlives_the_page_the_project_and_the_window() {
    let home = Home::new(|_| {});
    let (p, q) = (home.project("p", &TWO), home.project("q", &[("c.py", LONG)]));
    let mut h = open(&p, "a.py");
    let first = flag_first(&mut h);
    write(&mut h, "Say hello");
    show(&mut h, "b.py");
    assert_eq!(wish(&p, first), "Say hello");
    let second = flag_first(&mut h);
    write(&mut h, "Say goodbye");
    h.state_mut().open_folder(&q);
    assert_eq!(wish(&p, second), "Say goodbye");
    show(&mut h, "c.py");
    let third = flag_first(&mut h);
    write(&mut h, "Say nothing");
    eframe::App::on_exit(h.state_mut());
    assert_eq!(wish(&q, third), "Say nothing");
}

#[test]
fn a_wish_changed_on_the_phone_stays_changed() {
    let home = Home::new(|_| {});
    let p = home.project("p", &TWO);
    let mut h = open(&p, "a.py");
    let id = flag_first(&mut h);
    write(&mut h, "old wish");
    click(&mut h, "Words");
    assert_eq!(wish(&p, id), "old wish");
    let change = |f: &mut Flag| {
        f.prompt = "new wish".into();
        Ok(())
    };
    Project::open(&p).unwrap().edit_flag(id, change).unwrap();
    look(&mut h);
    click(&mut h, "Leave for a connected AI");
    assert_eq!(wish(&p, id), "new wish");
}

#[test]
fn a_cancelled_download_does_not_forget_the_next_one() {
    let home = Home::new(|_| {});
    let mut h = window_of(Some(home.project("p", &TWO)), [1240.0, 820.0]);
    let moving = || files::Moving {
        after: files::After::Save("a.py".into()),
        stop: Stop::default(),
        started: true,
        no_git: false,
    };
    let old = moving();
    h.state_mut().moving = Some(moving());
    h.state().send.send(News::Settled(old.stop, Err("cancelled".into()))).unwrap();
    h.run_steps(3);
    assert!(h.state().moving.is_some());
}

// ---------------------------------------------------------------- late answers

#[test]
fn late_errors_belong_to_the_project_and_the_ai_that_was_asked() {
    let slow = Fake::new("slow", true, 700);
    let good = Fake::new("good", false, 0);
    let home = Home::new(|p| p.ai = Some(slow.ai.clone()));
    let (p, q) = (home.project("p", &[("main.py", LONG)]), home.project("q", &[("main.py", "y = 5\n")]));
    let mut h = open(&p, "main.py");
    h.state_mut().open_folder(&q);
    show(&mut h, "main.py");
    h.state_mut().keep_ai(good.ai.clone());
    h.state_mut().plan();
    until(&mut h, "the new AI's words", |h| h.state().doc().is_some_and(|d| !d.words.is_empty()));
    wait(&mut h, 1000);
    let doc = h.state().doc().unwrap();
    assert!(doc.failure.is_none() && !doc.words.is_empty(), "{:?}", doc.failure);
}

#[test]
fn a_late_check_does_not_replace_the_next_choice() {
    let slow = Fake::new("slow", false, 600);
    let home = Home::new(|_| {});
    let mut h = window_of(Some(home.project("p", &TWO)), [1240.0, 820.0]);
    let ctx = h.ctx.clone();
    h.state_mut().begin(&ctx, Kind::Other);
    h.state_mut().set_up.ai = Some(slow.ai.clone());
    h.run_steps(3);
    click(&mut h, "Use this AI");
    assert!(h.state().set_up.checking);
    click(&mut h, "Back");
    h.state_mut().begin(&ctx, Kind::DeepSeek);
    wait(&mut h, 900);
    assert!(h.state().screen == Screen::SetUp && h.state().ai().is_none() && h.state().set_up.error.is_none());
}

#[test]
fn another_project_keeps_its_own_files_and_place() {
    let home = Home::new(|_| {});
    let (p, q) = (home.project("p", &TWO), home.project("q", &[("c.py", LONG)]));
    let mut h = window_of(Some(p.clone()), [1240.0, 820.0]);
    // The list of the project before, and a project from the internet that comes too late.
    h.state().send.send(News::Files(q.clone(), vec!["c.py".into()])).unwrap();
    let stop = Stop::default();
    h.state_mut().finder.getting = Some("some/repo".into());
    h.state_mut().finder.stop = stop.clone();
    h.state_mut().open_folder(&p);
    h.state().send.send(News::Brought(stop, Ok(q))).unwrap();
    h.run_steps(4);
    assert_eq!((h.state().files.len(), h.state().project.as_ref().unwrap().name()), (2, "p".to_string()));
}

#[test]
fn nobody_works_on_a_flag_after_the_window_closed() {
    let slow = Fake::new("slow", false, 20_000);
    let home = Home::new(|p| p.ai = Some(slow.ai.clone()));
    let p = home.project("p", &TWO);
    let mut h = open(&p, "a.py");
    let id = flag_first(&mut h);
    write(&mut h, "Say hello");
    click(&mut h, "Ask slow");
    until(&mut h, "the AI at work", |h| h.state().flags[0].status == Status::Working);
    eframe::App::on_exit(h.state_mut());
    let after = Project::open(&p).unwrap().flags().unwrap().remove(0);
    assert_eq!((after.id, after.status, after.prompt.as_str()), (id, Status::Draft, "Say hello"));
}

// ---------------------------------------------------------------- small things that confuse

#[test]
fn the_example_does_not_open_a_file_of_the_own_project() {
    let home = Home::new(|_| {});
    let p = home.project("p", &[("a.py", LONG), ("player.gd", "var x = 1\n")]);
    let mut h = open(&p, "a.py");
    click(&mut h, "Code");
    write(&mut h, "# mine\n");
    let ctx = h.ctx.clone();
    h.state_mut().open_example(&ctx);
    h.run_steps(3);
    assert!(h.state().problem.as_ref().is_some_and(|e| e.contains("not saved")));
    assert_eq!(h.state().doc().unwrap().file, "a.py");
}

#[test]
fn the_sentence_on_a_flag_leads_to_its_place() {
    let home = Home::new(|_| {});
    let many: String = (0..60).map(|i| format!("def f{i}():\n    a = {i}\n    b = {i}\n    print(a)\n\n")).collect();
    let p = home.project("p", &[("a.py", &many), TWO[1]]);
    let mut h = open(&p, "a.py");
    let i = h.state().docs[0].items.iter().position(|i| i.start == 55 * 5 + 2).unwrap();
    let words = crate::words::plain(&h.state().docs[0].said[i]);
    h.state_mut().add_flag(0, i);
    h.run_steps(4);
    let shown = |h: &Window| h.query_all_by_label(&words).filter(|n| n.rect().width() > 400.0).count();
    assert_eq!(shown(&h), 0);
    let card = h.get_all_by_label(&words).last().unwrap().rect().center();
    h.drag_at(card);
    h.drop_at(card);
    until(&mut h, "the place on the page", |h| shown(h) > 0);
    picture(&mut h, "flag-place");
}

#[test]
fn damaged_settings_are_kept_and_replaced() {
    let home = Home::new(|_| {});
    let file = home.0.path().join("config/settings.json");
    std::fs::write(&file, "{ \"account\": nul").unwrap();
    let mut h = window_of(None, [1240.0, 820.0]);
    assert!(h.state().problem.as_ref().is_some_and(|p| p.contains("settings-damaged-1.json")));
    h.state_mut().problem = None;
    h.state_mut().change_settings(|s| s.prefs_mut().asked = true);
    assert!(h.state().problem.is_none());
    assert!(std::fs::read_to_string(file.with_file_name("settings-damaged-1.json")).unwrap().contains("nul"));
}

#[test]
fn the_top_bar_fits_in_every_language_and_size() {
    let mut ai = Ai::new(Kind::Other, Way::Key);
    (ai.model, ai.address) = ("anthropic/claude-haiku-4.5".into(), "http://127.0.0.1:9/v1".into());
    let home = Home::new(|p| p.ai = Some(ai));
    let p = home.project("my-first-website", &TWO);
    let mut h = open(&p, "a.py");
    flag_first(&mut h);
    for language in ["en", "es", "pt", "fr", "de"] {
        h.state_mut().change_settings(|s| s.prefs_mut().language = language.into());
        h.state_mut().language_changed();
        for (edited, update) in [(false, false), (true, true)] {
            h.state_mut().docs[0].text = if edited { format!("{LONG}#") } else { LONG.into() };
            h.state_mut().updates.version = update.then(|| news::Version::Ready("9.9.9".into()));
            for wide in [760.0, 900.0, 1100.0, 1300.0, 1500.0] {
                h.set_size(egui::vec2(wide, 520.0));
                h.run_steps(3);
                let mut last = 0.0;
                let mut all: Vec<egui::Rect> = h
                    .query_all_by(|n| matches!(n.role(), Role::Button | Role::ComboBox | Role::RadioButton))
                    .map(|n| n.rect())
                    .filter(|r| r.top() < 20.0)
                    .collect();
                all.sort_by(|a, b| a.left().total_cmp(&b.left()));
                assert!(all.len() > 5);
                for r in all {
                    assert!(r.left() >= last - 0.5, "{language} at {wide}: {r:?} lies on something ending at {last}");
                    last = r.right();
                }
                assert!(last <= wide, "{language} at {wide}");
                if wide == 760.0 {
                    picture(&mut h, &format!("narrow-{language}-{update}"));
                }
            }
        }
    }
    h.set_size(egui::vec2(760.0, 520.0));
    h.state_mut().connect_open = true;
    h.run_steps(5);
    picture(&mut h, "narrow-connect");
    let close = h.state().t("ui_close");
    assert!(h.get_by_label(&close).rect().bottom() < 520.0);
}

#[test]
fn folders_with_the_same_name_can_be_told_apart() {
    let home = Home::new(|p| p.real_names = false);
    let mut files: Vec<(String, &str)> = vec![];
    for i in 0..30 {
        files.push((format!("client/ui/c{i}.py"), "x = 1\n"));
        files.push((format!("server/ui/s{i}.py"), "x = 1\n"));
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), *b)).collect();
    let mut h = window_of(Some(home.project("p", &files)), [1240.0, 820.0]);
    click(&mut h, "Client / Ui");
    assert!(has(&h, "(c0.py)") && !has(&h, "(s0.py)"));
}
