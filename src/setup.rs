//! `vibelens setup`: choosing an AI from a terminal.
//!
//! People can use it by hand, but it is mostly there so that an AI helper can do the setup.
//! The window notices the change and moves on by itself.

use crate::ai::{self, Ai, Kind, Way};
use crate::settings;
use std::io::{BufRead, Write};
use std::path::PathBuf;

pub const HELP: &str = "\
vibelens setup                     show what is chosen and what is on this computer
vibelens setup check               ask the chosen AI something tiny
vibelens setup models <ai>         list the models of an AI
vibelens setup use <ai> [options]  choose an AI, after checking that it works

  <ai>   openrouter, opencode, deepseek, local, huggingface, claude, chatgpt,
         gemini, other, command

  --model <name>       which model to use
  --address <url>      for `local` and `other`: an OpenAI-style address ending in /v1
  --command <line>     for `command`: reads the question on stdin, prints the answer
  --key-from-stdin     read the key from standard input, so it is not left in the history
  --program | --key    use the program on this computer, or a key";

pub fn run(args: &[String]) -> Result<(), String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] | ["status"] => status(),
        ["check"] => {
            let ai = settings::load()?.prefs().ai.ok_or("No AI is chosen yet")?;
            say(&format!("Asking {}…", ai.name()));
            ai.check()?;
            say("It works.");
            Ok(())
        }
        ["models", kind] => {
            let kind = parse(kind)?;
            let chosen = settings::load()?.prefs().ai.filter(|a| a.kind == kind);
            let ai = chosen.unwrap_or_else(|| Ai::new(kind, Way::Key));
            say(&ai.models()?.join("\n"));
            Ok(())
        }
        ["use", kind, ..] => choose(parse(kind)?, &args[2..]),
        _ => Err(format!("Not understood.\n\n{HELP}")),
    }
}

fn say(t: &str) {
    let _ = writeln!(std::io::stdout(), "{t}");
}

fn parse(id: &str) -> Result<Kind, String> {
    Kind::all().find(|k| k.id() == id.to_lowercase()).ok_or(format!("{id} is not an AI VibeLens knows\n\n{HELP}"))
}

fn status() -> Result<(), String> {
    let prefs = settings::load()?.prefs();
    match &prefs.ai {
        Some(a) => say(&format!(
            "Chosen: {} ({}), model {}",
            a.name(),
            a.kind.id(),
            if a.model.is_empty() { "chosen automatically" } else { &a.model }
        )),
        None => say("Chosen: none yet"),
    }
    for k in Kind::all() {
        if let Some(p) = k.program() {
            let at = ai::find(p).map_or("not installed".to_string(), |p| p.display().to_string());
            say(&format!("{}: program `{p}`: {at}", k.id()));
        }
    }
    let ollama = ai::find("ollama").map_or("not installed".to_string(), |p| p.display().to_string());
    say(&format!("local: program `ollama`: {ollama}"));
    for (name, address, models) in ai::local_servers() {
        say(&format!(
            "local: {name} is running at {address} with: {}",
            if models.is_empty() { "no models yet".into() } else { models.join(", ") }
        ));
    }
    say(&format!("\n{HELP}"));
    Ok(())
}

fn choose(kind: Kind, options: &[String]) -> Result<(), String> {
    let mut ai = Ai::easiest(kind);
    if options.iter().any(|o| o == "--program") {
        ai = Ai::new(kind, Way::Program);
    }
    if options.iter().any(|o| o == "--key" || o == "--key-from-stdin") {
        ai = Ai::new(kind, Way::Key);
    }
    let mut rest = options.iter();
    while let Some(o) = rest.next() {
        let mut value = || rest.next().cloned().ok_or(format!("{o} needs a value"));
        match o.as_str() {
            "--model" => ai.model = value()?,
            "--address" => ai.address = value()?,
            "--command" => ai.command = value()?,
            "--key-from-stdin" => {
                let mut line = String::new();
                std::io::stdin().lock().read_line(&mut line).map_err(|e| e.to_string())?;
                ai.key = line.trim().to_string();
            }
            "--program" | "--key" => {}
            _ => return Err(format!("{o} is not an option\n\n{HELP}")),
        }
    }
    if kind == Kind::Local && ai.model.is_empty() {
        let (_, address, models) =
            ai::local_servers().into_iter().next().ok_or("No model server is running on this computer")?;
        ai.model = models.into_iter().next().ok_or("The model server has no models yet")?;
        ai.address = address;
    }
    if !ai.is_ready() {
        return Err(match kind {
            Kind::Command => "Add --command".into(),
            Kind::Other => "Add --address and --model".into(),
            _ => format!("{} needs a key. Make one at {} and add --key-from-stdin", kind.name(), kind.website()),
        });
    }
    say(&format!("Asking {}…", ai.name()));
    ai.check()?;
    let name = ai.name();
    settings::change(|s| {
        let p = s.prefs_mut();
        p.ai = Some(ai);
        p.asked = true;
    })?;
    say(&format!("It works. VibeLens now uses {name}."));
    Ok(())
}

/// What to tell an AI helper that should do the setup.
pub fn brief(kind: Kind, language: &str) -> String {
    let me = program().display().to_string();
    let goal = match kind {
        Kind::Local => "a model that runs on this computer. Pick one that suits this computer's memory and graphics card. If Ollama is missing, help me install it".to_string(),
        k => format!("{} ({})", k.name(), k.id()),
    };
    format!(
        "Help me set up VibeLens, an app that explains my game's code in plain words. \
I want it to use {goal}. Talk to me in {language}, in plain words, one step at a time. I am not a programmer. \
Start by running: \"{me}\" setup \
It shows what is on this computer and the command that finishes the setup. \
Never ask me to paste a key into this chat. If one is needed, tell me to paste it into the VibeLens window. \
Ask before you install anything. You are done when \"{me}\" setup check says it works."
    )
}

/// Where VibeLens is. An AppImage runs from a folder that disappears, so the file itself counts.
pub fn program() -> PathBuf {
    let me = std::env::current_exe().unwrap_or_else(|_| "vibelens".into());
    match (std::env::var_os("APPIMAGE"), std::env::var_os("APPDIR")) {
        (Some(image), Some(inside)) if me.starts_with(&inside) => image.into(),
        _ => me,
    }
}

/// The helpers that can run commands, and are on this computer.
pub fn helpers() -> Vec<(&'static str, PathBuf)> {
    [("Claude Code", "claude"), ("OpenCode", "opencode"), ("Codex", "codex"), ("Gemini CLI", "gemini")]
        .into_iter()
        .filter_map(|(name, p)| Some((name, ai::find(p)?)))
        .collect()
}

fn helper_args(helper: &str, brief: String) -> Vec<String> {
    match helper {
        "OpenCode" => vec!["--prompt".into(), brief],
        "Gemini CLI" => vec!["--prompt-interactive".into(), brief],
        _ => vec![brief],
    }
}

/// Opens a terminal in which the helper does the setup, asking before each step as usual.
pub fn start_helper(helper: &str, path: &std::path::Path, brief: String) -> Result<(), String> {
    let mut words = vec![path.display().to_string()];
    words.extend(helper_args(helper, brief));
    open_terminal(&words)
}

#[cfg(target_os = "linux")]
fn open_terminal(words: &[String]) -> Result<(), String> {
    let known: [(&str, &[&str]); 9] = [
        ("konsole", &["-e"]),
        ("ptyxis", &["--"]),
        ("gnome-terminal", &["--"]),
        ("kgx", &["--"]),
        ("xfce4-terminal", &["-x"]),
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("x-terminal-emulator", &["-e"]),
        ("xterm", &["-e"]),
    ];
    let (terminal, flags) =
        known.iter().find_map(|(t, f)| Some((ai::find(t)?, f))).ok_or("No terminal program was found")?;
    let home = dirs::home_dir().unwrap_or_else(|| "/".into());
    std::process::Command::new(terminal)
        .args(*flags)
        .args(words)
        .current_dir(home)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn open_terminal(words: &[String]) -> Result<(), String> {
    let line = words.iter().map(|w| format!("'{}'", w.replace('\'', "'\\''"))).collect::<Vec<_>>().join(" ");
    let line = line.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!("tell application \"Terminal\"\nactivate\ndo script \"{line}\"\nend tell");
    std::process::Command::new("osascript").args(["-e", &script]).spawn().map(drop).map_err(|e| e.to_string())
}

#[cfg(windows)]
fn open_terminal(words: &[String]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NEW_CONSOLE: u32 = 0x0000_0010;
    std::process::Command::new(&words[0])
        .args(&words[1..])
        .creation_flags(NEW_CONSOLE)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_terminal(_: &[String]) -> Result<(), String> {
    Err("No terminal program was found".into())
}
