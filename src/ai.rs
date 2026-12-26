//! Talking to the AI the person chose.
//!
//! There are two ways in. Some AIs are programs already on the computer and signed in, so
//! VibeLens runs the program, hands it a question and reads the answer. The others are
//! reached at a web address, with a key.

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(240);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    OpenRouter,
    OpenCode,
    DeepSeek,
    /// A model running on this computer.
    Local,
    HuggingFace,
    Claude,
    ChatGpt,
    Gemini,
    /// Any other service with an OpenAI-style chat address.
    Other,
    /// Any program that reads a question and prints an answer.
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    Program,
    Key,
}

impl Kind {
    /// Shown first when VibeLens asks which AI to use.
    pub const FIRST: [Kind; 5] = [Kind::OpenRouter, Kind::OpenCode, Kind::DeepSeek, Kind::Local, Kind::HuggingFace];
    pub const FRONTIER: [Kind; 3] = [Kind::Claude, Kind::ChatGpt, Kind::Gemini];
    pub const REST: [Kind; 2] = [Kind::Other, Kind::Command];

    pub fn all() -> impl Iterator<Item = Kind> {
        Self::FIRST.into_iter().chain(Self::FRONTIER).chain(Self::REST)
    }

    /// The name used on the command line and in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Kind::OpenRouter => "openrouter",
            Kind::OpenCode => "opencode",
            Kind::DeepSeek => "deepseek",
            Kind::Local => "local",
            Kind::HuggingFace => "huggingface",
            Kind::Claude => "claude",
            Kind::ChatGpt => "chatgpt",
            Kind::Gemini => "gemini",
            Kind::Other => "other",
            Kind::Command => "command",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::OpenRouter => "OpenRouter",
            Kind::OpenCode => "OpenCode",
            Kind::DeepSeek => "DeepSeek",
            Kind::Local => "Local",
            Kind::HuggingFace => "Hugging Face",
            Kind::Claude => "Claude",
            Kind::ChatGpt => "ChatGPT",
            Kind::Gemini => "Gemini",
            Kind::Other => "API",
            Kind::Command => "CLI",
        }
    }

    /// The program that can answer for this AI, if it has one.
    pub fn program(self) -> Option<&'static str> {
        match self {
            Kind::OpenCode => Some("opencode"),
            Kind::Claude => Some("claude"),
            Kind::ChatGpt => Some("codex"),
            Kind::Gemini => Some("gemini"),
            _ => None,
        }
    }

    pub fn address(self) -> &'static str {
        match self {
            Kind::OpenRouter => "https://openrouter.ai/api/v1",
            Kind::OpenCode => "https://opencode.ai/inference/openai/v1",
            Kind::DeepSeek => "https://api.deepseek.com",
            Kind::Local => "http://localhost:11434/v1",
            Kind::HuggingFace => "https://router.huggingface.co/v1",
            Kind::Claude => "https://api.anthropic.com/v1",
            Kind::ChatGpt => "https://api.openai.com/v1",
            Kind::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Kind::Other | Kind::Command => "",
        }
    }

    /// Where a person makes a key, or gets the program.
    pub fn website(self) -> &'static str {
        match self {
            Kind::OpenRouter => "https://openrouter.ai/settings/keys",
            Kind::OpenCode => "https://opencode.ai/auth",
            Kind::DeepSeek => "https://platform.deepseek.com/api_keys",
            Kind::Local => "https://ollama.com/download",
            Kind::HuggingFace => "https://huggingface.co/settings/tokens",
            Kind::Claude => "https://platform.claude.com/settings/keys",
            Kind::ChatGpt => "https://platform.openai.com/api-keys",
            Kind::Gemini => "https://aistudio.google.com/apikey",
            Kind::Other | Kind::Command => "",
        }
    }

    /// A quick, cheap model. Short sentences need speed more than depth.
    pub fn model(self, way: Way) -> &'static str {
        match (self, way) {
            (Kind::Claude, Way::Program) => "haiku",
            (_, Way::Program) => "",
            // Costs nothing, so it works on a brand-new account.
            (Kind::OpenRouter, _) => "openrouter/free",
            (Kind::OpenCode, _) => "deepseek-v4.1-flash-free",
            (Kind::DeepSeek, _) => "deepseek-flash",
            (Kind::HuggingFace, _) => "deepseek-ai/DeepSeek-V4.1-Flash",
            (Kind::Claude, _) => "claude-haiku-5-5",
            _ => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ai {
    pub kind: Kind,
    pub way: Way,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub command: String,
    /// Only for keys that run out: how to renew one, and when it must be renewed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refresh: String,
    #[serde(default)]
    pub expires: u64,
}

impl Ai {
    pub fn new(kind: Kind, way: Way) -> Self {
        Self {
            kind,
            way,
            model: kind.model(way).into(),
            address: kind.address().into(),
            key: String::new(),
            command: String::new(),
            refresh: String::new(),
            expires: 0,
        }
    }

    /// The easiest way in: a program that is already here, or else a key.
    pub fn easiest(kind: Kind) -> Self {
        let here = kind == Kind::Command || kind.program().is_some_and(|p| find(p).is_some());
        Self::new(kind, if here { Way::Program } else { Way::Key })
    }

    /// What to call this AI on screen.
    pub fn name(&self) -> String {
        match self.kind {
            Kind::Local | Kind::Other if !self.model.is_empty() => self.model.clone(),
            Kind::Command => self.command.split_whitespace().next().unwrap_or("AI").to_string(),
            k => k.name().to_string(),
        }
    }

    /// Whether enough is filled in to try it.
    pub fn is_ready(&self) -> bool {
        let filled = |s: &str| !s.trim().is_empty();
        match (self.kind, self.way) {
            (Kind::Command, _) => filled(&self.command),
            (_, Way::Program) => true,
            (Kind::Local | Kind::Other, _) => filled(&self.address) && filled(&self.model),
            _ => filled(&self.key),
        }
    }

    /// Asks one question and waits for the whole answer.
    pub fn ask(&self, question: &str) -> Result<String, String> {
        if self.way == Way::Key && self.kind != Kind::Command {
            return self.post(question);
        }
        let model = self.model.trim();
        let args = |list: &[&str], flag: &str| {
            let mut out: Vec<String> = list.iter().map(|s| s.to_string()).collect();
            if !model.is_empty() {
                out.extend([flag.to_string(), model.to_string()]);
            }
            out
        };
        // The code being explained may come from strangers, so none of these may use tools,
        // change files, or load the project's own instructions.
        match self.kind {
            Kind::Claude => run(
                "claude",
                &args(
                    &[
                        "-p",
                        "--safe-mode",
                        "--tools",
                        "",
                        "--no-session-persistence",
                        "--system-prompt",
                        "Follow the instructions in the message. Reply only in the format it asks for.",
                    ],
                    "--model",
                ),
                question,
                &[],
            ),
            Kind::OpenCode => {
                let no_tools = r#"{"$schema":"https://opencode.ai/config.json","permissions":[{"action":"*","resource":"*","effect":"deny"}]}"#;
                run(
                    "opencode",
                    &args(&["run", "--standalone", "--archived"], "--model"),
                    question,
                    &[("opencode.jsonc", no_tools)],
                )
            }
            Kind::ChatGpt => {
                let mut a = args(&["exec", "--skip-git-repo-check", "--sandbox", "read-only"], "--model");
                a.push("-".into());
                run("codex", &a, question, &[])
            }
            Kind::Gemini => run("gemini", &args(&[], "--model"), question, &[]),
            _ => {
                let mut parts = self.command.split_whitespace().map(str::to_string);
                let program = parts.next().ok_or("The command is empty")?;
                run(&program, &parts.collect::<Vec<_>>(), question, &[])
            }
        }
    }

    fn post(&self, question: &str) -> Result<String, String> {
        let base = self.address.trim().trim_end_matches('/');
        let model = self.pick_model()?;
        let message = serde_json::json!([{ "role": "user", "content": question }]);
        let (url, body) = if self.kind == Kind::Claude {
            (
                format!("{base}/messages"),
                serde_json::json!({ "model": model, "max_tokens": 16000, "messages": message }),
            )
        } else {
            (format!("{base}/chat/completions"), serde_json::json!({ "model": model, "messages": message }))
        };
        let json = self.send(&url, Some(body))?;
        let text = if self.kind == Kind::Claude {
            let parts = json["content"].as_array().into_iter().flatten();
            Some(parts.filter_map(|p| p["text"].as_str()).collect::<String>()).filter(|t| !t.is_empty())
        } else {
            json["choices"][0]["message"]["content"].as_str().map(str::to_string)
        };
        text.ok_or_else(|| format!("{base} sent an answer VibeLens does not understand"))
    }

    fn pick_model(&self) -> Result<String, String> {
        let chosen = self.model.trim();
        if !chosen.is_empty() {
            return Ok(chosen.to_string());
        }
        // No favourite was set: take a small model from what this service offers.
        let all = self.models()?;
        let small = ["flash-lite", "nano", "flash", "mini", "luna", "haiku"];
        let odd = ["image", "audio", "tts", "embed", "live", "realtime", "transcribe", "search", "vision", "decision"];
        let usable: Vec<&String> = all.iter().filter(|m| !odd.iter().any(|o| m.contains(o))).collect();
        small
            .iter()
            .find_map(|s| usable.iter().rev().find(|m| m.contains(s)))
            .or(usable.first())
            .map(|m| m.to_string())
            .ok_or_else(|| "This service lists no models".to_string())
    }

    /// The models this AI offers.
    pub fn models(&self) -> Result<Vec<String>, String> {
        if self.way == Way::Program {
            return self.program_models();
        }
        let base = self.address.trim().trim_end_matches('/');
        let json = self.send(&format!("{base}/models"), None)?;
        let list = json["data"].as_array().ok_or_else(|| format!("{base} did not list its models"))?;
        let mut out: Vec<String> = list
            .iter()
            .filter_map(|m| m["id"].as_str())
            .map(|id| id.strip_prefix("models/").unwrap_or(id).to_string())
            .collect();
        out.sort();
        Ok(out)
    }

    fn program_models(&self) -> Result<Vec<String>, String> {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect();
        let ask = |program: &str, args: &[&str]| {
            run(program, &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), "", &[])
        };
        match self.kind {
            // These two print no list. The names stand for the newest model of each size.
            Kind::Claude => Ok(names(&["haiku", "sonnet", "opus", "fable"])),
            Kind::Gemini => Ok(names(&["flash-lite", "flash", "pro"])),
            Kind::OpenCode => Ok(opencode_models(&ask("opencode", &["models", "--standalone"])?)),
            Kind::ChatGpt => codex_models(&ask("codex", &["debug", "models"])?),
            _ => Err("This program lists no models".into()),
        }
    }

    fn send(&self, url: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
        let key = crate::account::fresh_key(self)?;
        let place = url.split('/').nth(2).unwrap_or(url).to_string();
        let agent = web(PATIENCE);
        let mut headers: Vec<(&str, String)> = vec![];
        if !key.trim().is_empty() {
            if self.kind == Kind::Claude {
                headers.push(("x-api-key", key.trim().to_string()));
            } else {
                headers.push(("Authorization", format!("Bearer {}", key.trim())));
            }
        }
        if self.kind == Kind::Claude {
            headers.push(("anthropic-version", "2023-06-01".into()));
        }
        let reply = match body {
            Some(b) => headers.iter().fold(agent.post(url), |r, (k, v)| r.header(*k, v)).send_json(b),
            None => headers.iter().fold(agent.get(url), |r, (k, v)| r.header(*k, v)).call(),
        };
        let mut reply = reply.map_err(|e| format!("{place}: {e}"))?;
        let status = reply.status();
        let text = reply.body_mut().read_to_string().map_err(|e| format!("{place}: {e}"))?;
        let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if !status.is_success() {
            let why = json["error"]["message"].as_str().or(json["error"].as_str()).unwrap_or(&text);
            return Err(format!("{place} {}: {}", status.as_u16(), first_line(why)));
        }
        Ok(json)
    }

    /// Asks something tiny, to find out whether this AI works.
    pub fn check(&self) -> Result<(), String> {
        self.ask("Reply with the single word: ready").map(drop)
    }
}

pub fn web(patience: Duration) -> ureq::Agent {
    ureq::Agent::config_builder().timeout_global(Some(patience)).http_status_as_error(false).build().into()
}

/// Model servers on this computer that answer right now, with their models.
pub fn local_servers() -> Vec<(&'static str, String, Vec<String>)> {
    [("Ollama", 11434), ("LM Studio", 1234), ("llama.cpp", 8080)]
        .into_iter()
        .filter_map(|(name, port)| {
            let address = format!("http://localhost:{port}/v1");
            let quick = web(Duration::from_millis(1500));
            let mut reply = quick.get(format!("{address}/models")).call().ok()?;
            let json: serde_json::Value = reply.body_mut().read_json().ok()?;
            let models = json["data"].as_array()?.iter().filter_map(|m| m["id"].as_str().map(str::to_string)).collect();
            Some((name, address, models))
        })
        .collect()
}

/// Has Ollama download a model. This can take minutes.
pub fn pull(model: &str) -> Result<(), String> {
    let body = serde_json::json!({ "model": model, "stream": false });
    let mut reply = web(Duration::from_secs(3 * 3600))
        .post("http://localhost:11434/api/pull")
        .send_json(body)
        .map_err(|e| e.to_string())?;
    let json: serde_json::Value = reply.body_mut().read_json().map_err(|e| e.to_string())?;
    match json["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(()),
    }
}

/// One `provider/model` on each line.
fn opencode_models(printed: &str) -> Vec<String> {
    printed.lines().map(plain_text).filter(|l| l.contains('/') && !l.contains(' ')).collect()
}

fn codex_models(printed: &str) -> Result<Vec<String>, String> {
    let json: serde_json::Value = serde_json::from_str(printed.trim()).unwrap_or_default();
    let list = json["models"].as_array().ok_or("codex did not list its models")?;
    let shown = list.iter().filter(|m| m["visibility"] == "list");
    Ok(shown.filter_map(|m| m["slug"].as_str()).map(str::to_string).collect())
}

pub(crate) fn first_line(t: &str) -> String {
    let line = t.lines().map(plain_text).find(|l| !l.is_empty()).unwrap_or_default();
    line.chars().take(300).collect()
}

/// Terminal programs colour their messages. Drops the colour codes.
fn plain_text(t: &str) -> String {
    let mut out = String::new();
    let mut chars = t.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(|c| c.is_ascii_alphabetic());
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// Finds a program the way a terminal would. Apps started from a desktop icon see a shorter
/// `PATH` than a terminal does, so the usual install places are checked as well.
pub fn find(program: &str) -> Option<PathBuf> {
    let direct = PathBuf::from(program);
    if direct.components().count() > 1 {
        return direct.is_file().then_some(direct);
    }
    let mut places: Vec<PathBuf> =
        std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if let Some(home) = dirs::home_dir() {
        for p in [".local/bin", ".claude/local", ".opencode/bin", ".npm-global/bin", ".bun/bin", ".volta/bin", "bin"] {
            places.push(home.join(p));
        }
    }
    places.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    if let Some(data) = dirs::data_dir() {
        places.push(data.join("npm"));
    }
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    places.iter().flat_map(|p| endings.iter().map(move |e| p.join(format!("{program}{e}")))).find(|p| p.is_file())
}

fn run(program: &str, args: &[String], question: &str, files: &[(&str, &str)]) -> Result<String, String> {
    let path = find(program).ok_or_else(|| format!("{program} was not found on this computer"))?;
    // An empty folder, so the program does not pick up the project's own instructions.
    let empty = tempfile::tempdir().map_err(|e| e.to_string())?;
    for (name, text) in files {
        std::fs::write(empty.path().join(name), text).map_err(|e| e.to_string())?;
    }
    let mut command = Command::new(&path);
    command.args(args).current_dir(empty.path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|e| format!("{program}: {e}"))?;
    let (mut stdin, mut stdout, mut stderr) = (
        child.stdin.take().ok_or("no input")?,
        child.stdout.take().ok_or("no output")?,
        child.stderr.take().ok_or("no errors")?,
    );
    // Reading and writing at once, or a long answer could block a long question.
    let question = question.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(question.as_bytes());
    });
    let (send, output) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = vec![];
        let _ = stdout.read_to_end(&mut bytes);
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    let (send, errors) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = vec![];
        let _ = stderr.read_to_end(&mut bytes);
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if started.elapsed() > PATIENCE => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} took longer than {} minutes", PATIENCE.as_secs() / 60));
            }
            None => std::thread::sleep(Duration::from_millis(40)),
        }
    };
    let moment = Duration::from_secs(5);
    let answer = output.recv_timeout(moment).unwrap_or_default();
    if status.success() && !answer.trim().is_empty() {
        return Ok(answer);
    }
    let complaint = errors.recv_timeout(moment).unwrap_or_default();
    // The line that names the error says more than the first line does.
    let named = complaint.lines().map(plain_text).find(|l| l.to_lowercase().starts_with("error"));
    let why =
        named.or_else(|| [complaint.as_str(), answer.as_str()].into_iter().map(first_line).find(|l| !l.is_empty()));
    Err(why.unwrap_or_else(|| format!("{program} stopped without an answer")))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn command(line: &str) -> Ai {
        Ai { command: line.into(), ..Ai::new(Kind::Command, Way::Program) }
    }

    #[test]
    fn a_program_gets_the_question_and_gives_the_answer() {
        let long = "word ".repeat(60_000);
        assert_eq!(command("cat").ask(&long).unwrap(), long);
    }

    #[test]
    fn failures_say_why() {
        assert!(command("no-such-program-here").ask("x").unwrap_err().contains("was not found"));
        assert!(command("ls /no/such/place").ask("x").unwrap_err().contains("/no/such/place"));
        assert_eq!(first_line("\u{1b}[0m\n> build\n"), "> build");
        assert!(command("true").ask("x").unwrap_err().contains("without an answer"));
    }

    #[test]
    fn programs_list_their_models() {
        let printed = "\u{1b}[0mopencode/big-pickle\nopenrouter/~z-ai/glm-latest:tee\n\nSome other message\n";
        assert_eq!(opencode_models(printed), ["opencode/big-pickle", "openrouter/~z-ai/glm-latest:tee"]);
        let printed = r#"{"models":[{"slug":"a","visibility":"list"},{"slug":"b","visibility":"hide"}]}"#;
        assert_eq!(codex_models(printed).unwrap(), ["a"]);
        assert!(codex_models("oops").is_err());
        assert!(Ai::new(Kind::Claude, Way::Program).models().unwrap().contains(&"haiku".to_string()));
    }

    #[test]
    fn answers_come_back_from_both_kinds_of_address() {
        let chat = serde_json::json!({"choices": [{"message": {"content": "hi"}}]}).to_string();
        let (at, seen) = crate::account::tests::serve(vec![chat]);
        let ai = Ai { address: at, model: "m".into(), key: "k1".into(), ..Ai::new(Kind::Other, Way::Key) };
        assert_eq!(ai.ask("q").unwrap(), "hi");
        let asked = seen.recv().unwrap();
        assert!(
            asked.starts_with("POST /chat/completions") && asked.to_lowercase().contains("authorization: bearer k1"),
            "{asked}"
        );

        let claude = serde_json::json!({"content": [{"type": "text", "text": "hello"}]}).to_string();
        let (at, seen) = crate::account::tests::serve(vec![claude]);
        let ai = Ai { address: at, key: "k2".into(), ..Ai::new(Kind::Claude, Way::Key) };
        assert_eq!(ai.ask("q").unwrap(), "hello");
        let asked = seen.recv().unwrap();
        assert!(asked.starts_with("POST /messages") && asked.contains("x-api-key: k2"), "{asked}");
    }
}
