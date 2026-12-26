//! Optional sign-in, and connecting to services without copying keys.
//!
//! VibeLens has no server. An account is a name for your flags plus your own settings, kept
//! on this computer. Signing in with GitHub or Hugging Face proves the name.

use crate::ai::{Ai, Kind, Way, web};
use crate::settings::{self, Account, AccountKind};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The public number of the VibeLens GitHub app. It is not a secret.
/// Whoever publishes a build registers the app once; see `docs/sign-in.md`.
pub const GITHUB_CLIENT_ID: Option<&str> = match option_env!("VIBELENS_GITHUB_CLIENT_ID") {
    Some(id) if !id.is_empty() => Some(id),
    _ => None,
};

/// Hugging Face lets an app identify itself with a public web page that describes it.
/// That page is `docs/huggingface-app.json` in this repository.
pub const HUGGINGFACE_CLIENT_ID: &str = match option_env!("VIBELENS_HUGGINGFACE_CLIENT_ID") {
    Some(id) => id,
    None => "https://raw.githubusercontent.com/Awperati/vibelens/main/docs/huggingface-app.json",
};

const PATIENCE: Duration = Duration::from_secs(20);
const SIGN_IN_PATIENCE: Duration = Duration::from_secs(600);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn random() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(base64url(&bytes))
}

pub(crate) fn base64url(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

pub(crate) fn encode(t: &str) -> String {
    t.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(t: &str) -> String {
    let bytes = t.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b'+', _) => {
                out.push(b' ');
                i += 1;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read(reply: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, String> {
    let mut reply = reply.map_err(|e| e.to_string())?;
    let status = reply.status();
    let text = reply.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let json: Value = serde_json::from_str(&text).unwrap_or_default();
    let wrong = json["error_description"].as_str().or(json["error"]["message"].as_str()).or(json["error"].as_str());
    // A device sign-in reports "not yet" as an error, and its caller handles that.
    if !status.is_success() && json["error"].as_str().is_none() {
        return Err(wrong.map_or_else(|| format!("the service answered {status}"), str::to_string));
    }
    Ok(json)
}

fn error_in(json: &Value) -> Option<String> {
    json["error_description"].as_str().or(json["error"].as_str()).map(str::to_string)
}

// -------------------------------------------------------------------- browser sign-in

/// A sign-in that finishes in the browser and comes back to a port on this computer.
pub struct BrowserSignIn {
    listener: TcpListener,
    back: String,
    verifier: String,
    state: String,
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>VibeLens</title><body style=\"font:18px system-ui;display:grid;place-items:center;height:90vh\"><p>Done. You can close this page and go back to VibeLens.</p>";

impl BrowserSignIn {
    pub fn new() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        Ok(Self { listener, back: format!("http://127.0.0.1:{port}/callback"), verifier: random()?, state: random()? })
    }

    fn challenge(&self) -> String {
        base64url(&Sha256::digest(self.verifier.as_bytes()))
    }

    pub fn openrouter_page(&self) -> String {
        // OpenRouter passes nothing back but the code, so the state rides in our own address.
        let back = format!("{}?state={}", self.back, self.state);
        format!(
            "https://openrouter.ai/auth?callback_url={}&code_challenge={}&code_challenge_method=S256",
            encode(&back),
            self.challenge()
        )
    }

    pub fn huggingface_page(&self) -> String {
        format!(
            "https://huggingface.co/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&code_challenge={}&code_challenge_method=S256",
            encode(HUGGINGFACE_CLIENT_ID),
            encode(&self.back),
            encode("openid profile inference-api"),
            self.state,
            self.challenge()
        )
    }

    /// Waits for the browser to come back with a code.
    fn wait(&self, stop: &AtomicBool) -> Result<String, String> {
        let started = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            if started.elapsed() > SIGN_IN_PATIENCE {
                return Err("the browser did not come back in time".into());
            }
            let Ok((stream, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
            let mut line = String::new();
            let mut reader = BufReader::new(stream);
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line.split_whitespace().nth(1).unwrap_or("");
            let (route, query) = path.split_once('?').unwrap_or((path, ""));
            let get = |name: &str| query.split('&').find_map(|q| q.strip_prefix(name)?.strip_prefix('=')).map(decode);
            // Anything on this computer can knock here. Only the right state counts.
            let ours = route == "/callback" && get("state").as_deref() == Some(&self.state);
            let (code, body) = if ours { ("200 OK", DONE_PAGE) } else { ("404 Not Found", "") };
            let mut stream = reader.into_inner();
            let _ = write!(
                stream,
                "HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            if !ours {
                continue;
            }
            return match get("code") {
                Some(c) => Ok(c),
                None => {
                    Err(get("error_description").or_else(|| get("error")).unwrap_or_else(|| "no code came back".into()))
                }
            };
        }
    }

    pub fn finish_openrouter(self, stop: &AtomicBool) -> Result<Ai, String> {
        self.finish_openrouter_at("https://openrouter.ai/api/v1", stop)
    }

    fn finish_openrouter_at(self, base: &str, stop: &AtomicBool) -> Result<Ai, String> {
        let code = self.wait(stop)?;
        let body = serde_json::json!({ "code": code, "code_verifier": self.verifier, "code_challenge_method": "S256" });
        let json = read(web(PATIENCE).post(format!("{base}/auth/keys")).send_json(body))?;
        let key = json["key"].as_str().ok_or_else(|| error_in(&json).unwrap_or("OpenRouter sent no key".into()))?;
        Ok(Ai { key: key.to_string(), ..Ai::new(Kind::OpenRouter, Way::Key) })
    }

    pub fn finish_huggingface(self, stop: &AtomicBool) -> Result<(Account, Ai), String> {
        self.finish_huggingface_at("https://huggingface.co", stop)
    }

    fn finish_huggingface_at(self, base: &str, stop: &AtomicBool) -> Result<(Account, Ai), String> {
        let code = self.wait(stop)?;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &self.back),
            ("client_id", HUGGINGFACE_CLIENT_ID),
            ("code_verifier", &self.verifier),
        ];
        let json = read(web(PATIENCE).post(format!("{base}/oauth/token")).send_form(form))?;
        let mut ai = Ai::new(Kind::HuggingFace, Way::Key);
        take_token(&mut ai, &json)?;
        let who = read(
            web(PATIENCE)
                .get(format!("{base}/oauth/userinfo"))
                .header("Authorization", format!("Bearer {}", ai.key))
                .call(),
        )?;
        let name = who["preferred_username"].as_str().ok_or("Hugging Face did not say who you are")?;
        Ok((Account::new(AccountKind::HuggingFace, name), ai))
    }
}

fn take_token(ai: &mut Ai, json: &Value) -> Result<(), String> {
    let key = json["access_token"].as_str().ok_or_else(|| error_in(json).unwrap_or("no token came back".into()))?;
    ai.key = key.to_string();
    if let Some(r) = json["refresh_token"].as_str() {
        ai.refresh = r.to_string();
    }
    ai.expires = json["expires_in"].as_u64().map_or(0, |s| now() + s);
    Ok(())
}

/// The key to use now. Hugging Face keys run out after a while and are renewed here.
pub fn fresh_key(ai: &Ai) -> Result<String, String> {
    fresh_key_at("https://huggingface.co", ai)
}

fn fresh_key_at(base: &str, ai: &Ai) -> Result<String, String> {
    static ONE_AT_A_TIME: Mutex<Vec<(String, Ai)>> = Mutex::new(vec![]);
    let runs_out = |a: &Ai| a.expires != 0 && now() + 60 >= a.expires;
    if ai.refresh.is_empty() || !runs_out(ai) {
        return Ok(ai.key.clone());
    }
    // Several translations may notice at once. The first renews, the rest use its key.
    let mut renewed = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, a)) = renewed.iter().find(|(old, a)| *old == ai.refresh && !runs_out(a)) {
        return Ok(a.key.clone());
    }
    let latest = renewed.iter().find(|(old, _)| *old == ai.refresh).map_or(ai, |(_, a)| a).clone();
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", latest.refresh.as_str()),
        ("client_id", HUGGINGFACE_CLIENT_ID),
    ];
    let json = read(web(PATIENCE).post(format!("{base}/oauth/token")).send_form(form))?;
    let mut new = latest.clone();
    take_token(&mut new, &json)?;
    let key = new.key.clone();
    settings::change(|s| {
        for p in s.prefs.values_mut() {
            if let Some(a) = p.ai.as_mut().filter(|a| a.refresh == latest.refresh || a.refresh == ai.refresh) {
                (a.key, a.refresh, a.expires) = (new.key.clone(), new.refresh.clone(), new.expires);
            }
        }
    })?;
    renewed.retain(|(old, _)| *old != ai.refresh);
    renewed.push((ai.refresh.clone(), new));
    Ok(key)
}

// -------------------------------------------------------------------- GitHub

/// A short code the person types on GitHub's website.
#[derive(Clone, Debug)]
pub struct GitHubCode {
    pub code: String,
    pub page: String,
    device: String,
    wait: u64,
}

pub fn github_start(client: &str) -> Result<GitHubCode, String> {
    github_start_at("https://github.com", client)
}

fn github_start_at(base: &str, client: &str) -> Result<GitHubCode, String> {
    let json = read(
        web(PATIENCE)
            .post(format!("{base}/login/device/code"))
            .header("Accept", "application/json")
            .send_form([("client_id", client)]),
    )?;
    let get = |k: &str| json[k].as_str().map(str::to_string);
    match (get("user_code"), get("verification_uri"), get("device_code")) {
        (Some(code), Some(page), Some(device)) if page.starts_with("https://github.com/") => {
            Ok(GitHubCode { code, page, device, wait: json["interval"].as_u64().unwrap_or(5) })
        }
        _ => Err(error_in(&json).unwrap_or("GitHub sent no code".into())),
    }
}

pub fn github_finish(client: &str, code: &GitHubCode, stop: &AtomicBool) -> Result<Account, String> {
    github_finish_at("https://github.com", "https://api.github.com", client, code, stop)
}

fn github_finish_at(
    base: &str,
    api: &str,
    client: &str,
    code: &GitHubCode,
    stop: &AtomicBool,
) -> Result<Account, String> {
    let mut wait = code.wait;
    let token = loop {
        for _ in 0..wait * 10 {
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let form = [
            ("client_id", client),
            ("device_code", code.device.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ];
        let json = read(
            web(PATIENCE)
                .post(format!("{base}/login/oauth/access_token"))
                .header("Accept", "application/json")
                .send_form(form),
        )?;
        if let Some(t) = json["access_token"].as_str() {
            break t.to_string();
        }
        match json["error"].as_str() {
            Some("authorization_pending") => {}
            Some("slow_down") => wait += 5,
            _ => return Err(error_in(&json).unwrap_or("GitHub did not finish the sign-in".into())),
        }
    };
    // The token answers one question, "who is this?", and is then forgotten.
    let who = read(
        web(PATIENCE)
            .get(format!("{api}/user"))
            .header("Authorization", format!("Bearer {token}"))
            .header("User-Agent", "VibeLens")
            .call(),
    )?;
    let name = who["login"].as_str().ok_or("GitHub did not say who you are")?;
    Ok(Account::new(AccountKind::GitHub, name))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Read;
    use std::sync::mpsc::{Receiver, channel};

    /// A web server for tests: gives these answers in order and passes on what was asked.
    pub fn serve(answers: Vec<String>) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        let (send, seen) = channel();
        std::thread::spawn(move || {
            for a in answers {
                let (stream, _) = listener.accept().unwrap();
                let mut r = BufReader::new(stream);
                let (mut head, mut size) = (String::new(), 0);
                loop {
                    let mut l = String::new();
                    r.read_line(&mut l).unwrap();
                    if let Some(n) = l.to_lowercase().strip_prefix("content-length:") {
                        size = n.trim().parse().unwrap();
                    }
                    if l.trim().is_empty() {
                        break;
                    }
                    head.push_str(&l);
                }
                let mut body = vec![0; size];
                r.read_exact(&mut body).unwrap();
                let _ = send.send(format!("{head}\n{}", String::from_utf8_lossy(&body)));
                let mut s = r.into_inner();
                write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{a}", a.len()).unwrap();
            }
        });
        (at, seen)
    }

    fn browser_returns(back: &str, query: &str) -> u16 {
        web(PATIENCE).get(format!("{back}?{query}")).call().unwrap().status().as_u16()
    }

    #[test]
    fn known_hashes_come_out_right() {
        // The example from RFC 7636.
        let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(base64url(&Sha256::digest(v.as_bytes())), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(decode(&encode("a b/ü?&")), "a b/ü?&");
    }

    #[test]
    fn openrouter_connects_and_ignores_strangers() {
        let (at, seen) = serve(vec![r#"{"key":"sk-or-1"}"#.into()]);
        let flow = BrowserSignIn::new().unwrap();
        assert!(flow.openrouter_page().contains("code_challenge_method=S256"));
        let (back, state, verifier) = (flow.back.clone(), flow.state.clone(), flow.verifier.clone());
        let t = std::thread::spawn(move || flow.finish_openrouter_at(&at, &AtomicBool::new(false)));
        assert_eq!(browser_returns(&back, "code=evil&state=wrong"), 404);
        assert_eq!(browser_returns(&back, &format!("state={state}&code=good")), 200);
        assert_eq!(t.join().unwrap().unwrap().key, "sk-or-1");
        let asked = seen.recv().unwrap();
        assert!(asked.contains("\"good\"") && asked.contains(&verifier), "{asked}");
    }

    #[test]
    fn huggingface_links_the_account_and_its_models() {
        let (at, _seen) = serve(vec![
            r#"{"access_token":"hf_1","refresh_token":"r1","expires_in":3600}"#.into(),
            r#"{"preferred_username":"ada"}"#.into(),
        ]);
        let flow = BrowserSignIn::new().unwrap();
        let (back, state) = (flow.back.clone(), flow.state.clone());
        let t = std::thread::spawn(move || flow.finish_huggingface_at(&at, &AtomicBool::new(false)));
        browser_returns(&back, &format!("code=c&state={state}"));
        let (who, ai) = t.join().unwrap().unwrap();
        assert_eq!((who.name.as_str(), ai.key.as_str(), ai.refresh.as_str()), ("ada", "hf_1", "r1"));
        assert!(ai.expires > now() + 3000);
        assert_eq!(fresh_key(&ai).unwrap(), "hf_1");
    }

    #[test]
    fn a_refused_sign_in_says_so() {
        let flow = BrowserSignIn::new().unwrap();
        let (back, state) = (flow.back.clone(), flow.state.clone());
        let t = std::thread::spawn(move || flow.finish_openrouter(&AtomicBool::new(false)));
        browser_returns(&back, &format!("error=access_denied&state={state}"));
        assert_eq!(t.join().unwrap().unwrap_err(), "access_denied");
    }

    #[test]
    fn github_waits_until_the_code_is_typed() {
        let (at, seen) = serve(vec![
            r#"{"device_code":"d","user_code":"AB-CD","verification_uri":"https://github.com/login/device","interval":0}"#.into(),
            r#"{"error":"authorization_pending"}"#.into(),
            r#"{"access_token":"t"}"#.into(),
            r#"{"login":"ada"}"#.into(),
        ]);
        let code = github_start_at(&at, "id").unwrap();
        assert_eq!(code.code, "AB-CD");
        let who = github_finish_at(&at, &at, "id", &code, &AtomicBool::new(false)).unwrap();
        assert_eq!((who.kind, who.name.as_str()), (AccountKind::GitHub, "ada"));
        assert_eq!(seen.iter().count(), 4);
    }
}
