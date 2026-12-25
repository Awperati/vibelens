//! What the phone's screens can ask for. Some questions are answered on the phone,
//! the rest go to the linked computer.

use crate::{Caller, Invite, Reach, endpoint};
use iroh::{EndpointAddr, EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::runtime::Runtime;

const TEXTS: &[(&str, &str)] = &[
    ("en", include_str!("../../locales/en.json")),
    ("es", include_str!("../../locales/es.json")),
    ("pt", include_str!("../../locales/pt.json")),
    ("fr", include_str!("../../locales/fr.json")),
    ("de", include_str!("../../locales/de.json")),
    ("zh", include_str!("../../locales/zh.json")),
    ("ja", include_str!("../../locales/ja.json")),
];

/// Kept in the app's own folder, which other apps cannot read.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Memory {
    #[serde(default)]
    key: String,
    #[serde(default)]
    computer: Option<EndpointId>,
    /// The computer's name, to say which one this phone is linked to.
    #[serde(default)]
    name: String,
    #[serde(default)]
    language: String,
}

pub struct Local {
    file: PathBuf,
    memory: Mutex<Memory>,
    caller: Mutex<Option<Arc<Caller>>>,
    endpoint: tokio::sync::OnceCell<iroh::Endpoint>,
    runtime: Runtime,
    reach: Reach,
    /// Where the computer is, when it cannot be looked up. Only tests need this.
    pub shortcut: Option<EndpointAddr>,
}

fn problem(kind: &str, why: impl ToString) -> Value {
    json!({ "problem": kind, "why": why.to_string() })
}

impl Local {
    pub fn new(folder: &Path, reach: Reach) -> Result<Self, String> {
        let file = folder.join("link.json");
        let mut memory: Memory = match fs::read_to_string(&file) {
            Ok(t) => serde_json::from_str(&t).unwrap_or_default(),
            Err(_) => Memory::default(),
        };
        if key(&memory.key).is_none() {
            let mut fresh = [0; 32];
            getrandom::fill(&mut fresh).map_err(|e| e.to_string())?;
            // The computer knows this phone by its key, so a new key means linking again.
            memory = Memory { key: data_encoding::HEXLOWER.encode(&fresh), ..Memory::default() };
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let local = Self {
            file,
            memory: Mutex::new(memory),
            caller: Mutex::new(None),
            endpoint: tokio::sync::OnceCell::new(),
            runtime,
            reach,
            shortcut: None,
        };
        local.save()?;
        Ok(local)
    }

    fn memory(&self) -> Memory {
        self.memory.lock().unwrap().clone()
    }

    fn change(&self, edit: impl FnOnce(&mut Memory)) -> Result<(), String> {
        edit(&mut self.memory.lock().unwrap());
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string(&self.memory()).map_err(|e| e.to_string())?;
        let fresh = self.file.with_extension("new");
        let mut f = fs::File::create(&fresh).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).and_then(|()| f.sync_all()).map_err(|e| e.to_string())?;
        fs::rename(&fresh, &self.file).map_err(|e| e.to_string())
    }

    /// Answers a question from the screens. Waits as long as it takes, so not for the main thread.
    pub fn ask(&self, question: &str) -> String {
        let answer = match serde_json::from_str::<Value>(question) {
            Ok(q) => self.answer(&q, question),
            Err(e) => problem("other", e),
        };
        answer.to_string()
    }

    fn answer(&self, q: &Value, text: &str) -> Value {
        match q["op"].as_str().unwrap_or("") {
            "start" => {
                let m = self.memory();
                let wanted = if m.language.is_empty() { q["language"].as_str().unwrap_or("en") } else { &m.language };
                json!({ "linked": m.computer.is_some(), "computer": m.name, "texts": texts(wanted) })
            }
            "scan" => json!({ "code": scan(q).filter(|t| Invite::read(t).is_some()) }),
            "link" => self.link(q["code"].as_str().unwrap_or(""), q["name"].as_str().unwrap_or("Android")),
            "unlink" => {
                let _ = self.send(r#"{"op":"unlink"}"#);
                self.forget()
            }
            _ => {
                let answer = self.send(text);
                match answer["problem"].as_str() {
                    Some("removed") => {
                        let _ = self.forget();
                    }
                    None => {
                        // Buttons follow the language that the sentences are in.
                        if let Some(l) = answer["language"].as_str().filter(|l| *l != self.memory().language) {
                            let _ = self.change(|m| m.language = l.into());
                        }
                    }
                    _ => {}
                }
                answer
            }
        }
    }

    fn forget(&self) -> Value {
        *self.caller.lock().unwrap() = None;
        match self.change(|m| {
            m.computer = None;
            m.name.clear();
        }) {
            Ok(()) => json!({ "ok": true }),
            Err(e) => problem("other", e),
        }
    }

    fn caller(&self, computer: EndpointId) -> Result<Arc<Caller>, String> {
        let mut caller = self.caller.lock().unwrap();
        if let Some(c) = &*caller {
            return Ok(c.clone());
        }
        let key = key(&self.memory().key).ok_or("this phone has no key")?;
        let endpoint = self.runtime.block_on(self.endpoint.get_or_try_init(|| endpoint(key, self.reach)))?.clone();
        let address = self.shortcut.clone().unwrap_or_else(|| EndpointAddr::new(computer));
        let fresh = Arc::new(Caller::new(endpoint, address));
        *caller = Some(fresh.clone());
        Ok(fresh)
    }

    fn link(&self, code: &str, name: &str) -> Value {
        let Some(invite) = Invite::read(code) else { return problem("bad_code", "") };
        *self.caller.lock().unwrap() = None;
        let question = json!({ "op": "link", "once": ticket(), "secret": invite.secret_text(), "name": name });
        let answer = self.send_to(invite.computer, &question.to_string());
        if answer["problem"].is_null() {
            let computer = answer["computer"].as_str().unwrap_or("").to_string();
            if let Err(e) = self.change(|m| {
                m.computer = Some(invite.computer);
                m.name = computer;
            }) {
                return problem("other", e);
            }
        } else {
            *self.caller.lock().unwrap() = None;
        }
        answer
    }

    fn send(&self, question: &str) -> Value {
        match self.memory().computer {
            Some(c) => self.send_to(c, question),
            None => problem("removed", ""),
        }
    }

    fn send_to(&self, computer: EndpointId, question: &str) -> Value {
        let caller = match self.caller(computer) {
            Ok(c) => c,
            Err(e) => return problem("away", e),
        };
        match self.runtime.block_on(caller.ask(question)) {
            Ok(a) => serde_json::from_str(&a).unwrap_or_else(|e| problem("other", e)),
            Err(e) => problem("away", e),
        }
    }
}

/// Names one question, so that the computer can tell a repeat from a new one.
fn ticket() -> String {
    let mut b = [0; 12];
    let _ = getrandom::fill(&mut b);
    data_encoding::HEXLOWER.encode(&b)
}

fn key(text: &str) -> Option<SecretKey> {
    let bytes = data_encoding::HEXLOWER.decode(text.as_bytes()).ok()?;
    Some(SecretKey::from_bytes(&bytes.try_into().ok()?))
}

/// The labels the phone uses, in the closest language there is.
fn texts(language: &str) -> Value {
    let short = language.to_lowercase();
    let short = short.split(['-', '_']).next().unwrap_or("en");
    let read = |code: &str| {
        let (_, json) = TEXTS.iter().find(|(c, _)| *c == code)?;
        serde_json::from_str::<Value>(json).ok()
    };
    let mut found = read(short).or_else(|| read("en")).unwrap_or_default();
    let mut phrases = found["phrases"].take();
    if let Some(all) = phrases.as_object_mut() {
        all.retain(|k, _| ["ui_", "ph_", "kind_"].iter().any(|p| k.starts_with(p)));
    }
    phrases
}

/// Looks for a QR code in one grey picture from the camera.
fn scan(q: &Value) -> Option<String> {
    let (w, h) = (q["w"].as_u64()? as usize, q["h"].as_u64()? as usize);
    let grey = data_encoding::BASE64.decode(q["grey"].as_str()?.as_bytes()).ok()?;
    if w == 0 || h == 0 || grey.len() != w.checked_mul(h)? {
        return None;
    }
    let mut picture = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| grey[y * w + x]);
    picture.detect_grids().into_iter().find_map(|g| g.decode().ok()).map(|(_, text)| text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_remembers_its_key_and_speaks_the_language() {
        let dir = std::env::temp_dir().join(format!("vibelens-phone-{}", ticket()));
        fs::create_dir(&dir).unwrap();
        let first = Local::new(&dir, Reach::ThisComputer).unwrap();
        let key = first.memory().key;
        assert_eq!(Local::new(&dir, Reach::ThisComputer).unwrap().memory().key, key);
        let start: Value = serde_json::from_str(&first.ask(r#"{"op":"start","language":"de-AT"}"#)).unwrap();
        assert_eq!((start["linked"].as_bool(), start["texts"]["ph_link"].as_str()), (Some(false), Some("Verbinden")));
        let odd: Value = serde_json::from_str(&first.ask(r#"{"op":"start","language":"xx"}"#)).unwrap();
        assert_eq!(odd["texts"]["ph_link"], "Link");
        let bad: Value = serde_json::from_str(&first.ask(r#"{"op":"link","code":"hello"}"#)).unwrap();
        assert_eq!(bad["problem"], "bad_code");
        let none: Value = serde_json::from_str(&first.ask(r#"{"op":"home"}"#)).unwrap();
        assert_eq!(none["problem"], "removed");
        fs::remove_dir_all(dir).unwrap();
    }
}
