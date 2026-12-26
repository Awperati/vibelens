//! The link to a phone: this computer waits for phones it knows, and answers what they ask.
//!
//! A phone sees the folder that is open here, in the same words as the window. It can flag
//! sentences, ask the AI, and accept a change. It cannot send code of its own.

use crate::ai::Ai;
use crate::lang::{self, Lang};
use crate::reader::{self, Reading};
use crate::settings;
use crate::store::{Flag, Project, Status, Words, dedent};
use crate::translate::{self, AT_ONCE, Item};
use crate::words::{Role, Span, plain};
use crate::work::{self, AT_A_TIME, Tongue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vibelens_phone::iroh::endpoint::Connection;
use vibelens_phone::iroh::{Endpoint, EndpointAddr, EndpointId, SecretKey};
use vibelens_phone::{Invite, Reach, endpoint, read_question, write};

const FILE: &str = "phones.json";
const INVITE_LASTS: Duration = Duration::from_secs(600);
/// Answers kept in case a phone did not hear them and asks again.
const KEPT_ANSWERS: usize = 64;
const MOST_PHONES: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Phone {
    pub id: EndpointId,
    pub name: String,
    pub since: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Known {
    /// Whether phones may connect. Off until the person switches it on.
    #[serde(default)]
    on: bool,
    /// This computer's identity. Phones recognise it by this.
    #[serde(default)]
    key: String,
    #[serde(default)]
    phones: Vec<Phone>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Off,
    Starting,
    Ready,
    Failed(String),
}

/// Translation of one file for a phone.
#[derive(Clone, Default)]
struct Job {
    busy: bool,
    done: usize,
    all: usize,
    failure: Option<String>,
    allowed: usize,
}

struct Inside {
    state: State,
    /// Counts starts, so that an old one that finishes late changes nothing.
    turn: u64,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    address: Option<EndpointAddr>,
    invite: Option<(Invite, Instant)>,
    folder: Option<PathBuf>,
    jobs: HashMap<(PathBuf, String, String), Job>,
    answered: VecDeque<(EndpointId, String, String)>,
    /// Questions that are being worked on. A phone repeats itself when an answer takes long.
    busy: Vec<(EndpointId, String)>,
}

pub struct Host {
    inside: Mutex<Inside>,
    /// Called when something changed that a window may want to show.
    wake: Box<dyn Fn() + Send + Sync>,
    reach: Reach,
}

impl Host {
    pub fn new(reach: Reach, wake: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            inside: Mutex::new(Inside {
                state: State::Off,
                turn: 0,
                stop: None,
                address: None,
                invite: None,
                folder: None,
                jobs: HashMap::new(),
                answered: VecDeque::new(),
                busy: vec![],
            }),
            wake: Box::new(wake),
            reach,
        })
    }

    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.inside.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn state(&self) -> State {
        self.inside().state.clone()
    }

    pub fn address(&self) -> Option<EndpointAddr> {
        self.inside().address.clone()
    }

    /// The only folder that phones can see.
    pub fn set_folder(&self, folder: &Path) {
        self.inside().folder = Some(folder.to_path_buf());
    }

    pub fn phones() -> Vec<Phone> {
        settings::load_file::<Known>(FILE).unwrap_or_default().phones
    }

    pub fn is_on() -> bool {
        settings::load_file::<Known>(FILE).is_ok_and(|k| k.on)
    }

    pub fn forget(&self, id: EndpointId) -> Result<(), String> {
        settings::change_file(FILE, |k: &mut Known| k.phones.retain(|p| p.id != id)).map(drop)
    }

    /// Waits for phones from now on, also after the next start of VibeLens.
    pub fn switch_on(self: &Arc<Self>) {
        if matches!(self.state(), State::Starting | State::Ready) {
            return;
        }
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let turn = {
            let mut i = self.inside();
            i.turn += 1;
            i.state = State::Starting;
            i.stop = Some(stop);
            i.turn
        };
        let host = self.clone();
        std::thread::spawn(move || {
            let result = host.clone().serve(turn, stopped);
            host.settle(turn, result.map_or_else(State::Failed, |()| State::Off));
        });
    }

    pub fn switch_off(&self) -> Result<(), String> {
        {
            let mut i = self.inside();
            i.turn += 1;
            i.state = State::Off;
            i.invite = None;
            i.address = None;
            // Dropping the sender ends the thread that serves.
            i.stop = None;
        }
        settings::change_file(FILE, |k: &mut Known| k.on = false).map(drop)
    }

    fn settle(&self, turn: u64, state: State) {
        let mut i = self.inside();
        if i.turn == turn {
            i.state = state;
        }
        drop(i);
        (self.wake)();
    }

    fn serve(self: Arc<Self>, turn: u64, stopped: tokio::sync::oneshot::Receiver<()>) -> Result<(), String> {
        let mut fresh = [0; 32];
        getrandom::fill(&mut fresh).map_err(|e| e.to_string())?;
        let known = settings::change_file(FILE, |k: &mut Known| {
            k.on = true;
            if key(&k.key).is_none() {
                k.key = hex(&fresh);
            }
        })?;
        let key = key(&known.key).ok_or("this computer has no key")?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        runtime.block_on(async {
            let endpoint = endpoint(key, self.reach).await?;
            let host = self.clone();
            let ready = async {
                if self.reach == Reach::Anywhere {
                    endpoint.online().await;
                }
                self.inside().address = Some(endpoint.addr());
                self.settle(turn, State::Ready);
                std::future::pending::<()>().await;
            };
            tokio::select! {
                _ = stopped => {}
                () = ready => {}
                () = host.welcome(&endpoint) => {}
            }
            endpoint.close().await;
            Ok(())
        })
    }

    async fn welcome(self: Arc<Self>, endpoint: &Endpoint) {
        while let Some(incoming) = endpoint.accept().await {
            let host = self.clone();
            tokio::spawn(async move {
                if let Ok(connection) = incoming.await {
                    host.talk(connection).await;
                }
            });
        }
    }

    async fn talk(self: Arc<Self>, connection: Connection) {
        let id = connection.remote_id();
        while let Ok((mut to, mut from)) = connection.accept_bi().await {
            let host = self.clone();
            tokio::spawn(async move {
                let Ok(question) = read_question(&mut from).await else { return };
                let answer = tokio::task::spawn_blocking(move || host.reply(id, &question)).await;
                if let Ok(answer) = answer {
                    let _ = write(&mut to, answer.as_bytes()).await;
                }
            });
        }
    }

    // ------------------------------------------------------------ linking

    /// What to show as a QR code. It stays the same until it is used, closed or too old.
    pub fn invite(&self) -> Option<Invite> {
        let mut i = self.inside();
        let id = i.address.as_ref()?.id;
        if i.invite.as_ref().is_none_or(|(_, made)| made.elapsed() > INVITE_LASTS) {
            i.invite = Some((Invite::new(id).ok()?, Instant::now()));
        }
        i.invite.as_ref().map(|(x, _)| x.clone())
    }

    pub fn close_invite(&self) {
        self.inside().invite = None;
    }

    fn link(&self, id: EndpointId, q: &Value) -> Value {
        let given = q["secret"].as_str().unwrap_or("");
        let right = {
            let mut i = self.inside();
            let right = i
                .invite
                .as_ref()
                .is_some_and(|(x, made)| made.elapsed() <= INVITE_LASTS && same(&x.secret_text(), given));
            if right {
                i.invite = None;
            }
            right
        };
        if !right {
            return problem("old_code", "");
        }
        let name: String = q["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(40).collect();
        let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let phone = Phone { id, name: if name.trim().is_empty() { "Android".into() } else { name }, since };
        let saved = settings::change_file(FILE, |k: &mut Known| {
            k.phones.retain(|p| p.id != id);
            k.phones.push(phone);
            let extra = k.phones.len().saturating_sub(MOST_PHONES);
            k.phones.drain(..extra);
        });
        (self.wake)();
        match saved {
            Ok(_) => {
                json!({ "computer": computer(), "language": settings::load().unwrap_or_default().prefs().language })
            }
            Err(e) => problem("other", e),
        }
    }

    // ------------------------------------------------------------ answering

    fn reply(self: &Arc<Self>, id: EndpointId, question: &[u8]) -> String {
        let Ok(q) = serde_json::from_slice::<Value>(question) else {
            return problem("other", "not understood").to_string();
        };
        let once = q["once"].as_str().unwrap_or("").to_string();
        let me = (id, once.clone());
        let since = Instant::now();
        while !once.is_empty() {
            let mut inside = self.inside();
            if let Some((_, _, a)) = inside.answered.iter().find(|(i, o, _)| *i == id && *o == once) {
                return a.clone();
            }
            if !inside.busy.contains(&me) || since.elapsed() > Duration::from_secs(300) {
                inside.busy.push(me.clone());
                break;
            }
            drop(inside);
            std::thread::sleep(Duration::from_millis(50));
        }
        let answer = if q["op"] == "link" {
            self.link(id, &q)
        } else if let Some(no) = Self::stranger(id) {
            no
        } else if q["op"] == "unlink" {
            let done = self.forget(id);
            (self.wake)();
            done.map_or_else(|e| problem("other", e), |()| json!({ "ok": true }))
        } else {
            self.answer(&q).unwrap_or_else(|e| match e.as_str() {
                "no_folder" | "lost" => problem(&e, ""),
                _ => problem("other", e),
            })
        };
        let text = answer.to_string();
        if !once.is_empty() {
            let mut i = self.inside();
            i.busy.retain(|b| *b != me);
            i.answered.push_back((id, once, text.clone()));
            if i.answered.len() > KEPT_ANSWERS {
                i.answered.pop_front();
            }
        }
        text
    }

    /// Why this phone gets no answer. A list that cannot be read just now is no reason to tell a
    /// phone that it was removed, because then it forgets this computer.
    fn stranger(id: EndpointId) -> Option<Value> {
        match settings::load_file::<Known>(FILE) {
            Ok(k) if k.phones.iter().any(|p| p.id == id) => None,
            Ok(_) => Some(problem("removed", "")),
            Err(e) => Some(problem("other", e)),
        }
    }

    fn answer(self: &Arc<Self>, q: &Value) -> Result<Value, String> {
        let folder = self.inside().folder.clone().ok_or("no_folder")?;
        let project = Project::open(&folder)?;
        let desk = Desk { host: self, project, prefs: settings::load()?.prefs() };
        let file = q["file"].as_str().unwrap_or("");
        let id = q["id"].as_u64().unwrap_or(0) as u32;
        let mut answer = match q["op"].as_str().unwrap_or("") {
            "home" => desk.home()?,
            "read" => desk.read(file, q["again"] == true, q["rest"] == true)?,
            "code" => desk.code(file, q["key"].as_str().unwrap_or(""))?,
            "flags" => desk.flags()?,
            "flag" => desk.flag(file, q["key"].as_str().unwrap_or(""), q["wish"].as_str().unwrap_or(""), &q["then"])?,
            "wish" => desk.wish(id, q["wish"].as_str().unwrap_or(""), &q["then"])?,
            "accept" => desk.accept(id, q["change"].as_str())?,
            "reopen" => desk.change(id, Flag::reopen)?,
            "done" => desk.change(id, |f| f.status = Status::Done)?,
            "delete" => desk.project.delete_flag(id).map(|()| json!({ "ok": true }))?,
            other => return Err(format!("this computer's VibeLens does not know “{other}”. Update it.")),
        };
        // Asking often is cheap when nothing changed.
        if let Some(seen) = q["seen"].as_str() {
            let now = stamp(&answer);
            if now == seen {
                return Ok(json!({ "same": true }));
            }
            answer["stamp"] = now.into();
        }
        Ok(answer)
    }

    fn job(&self, key: &(PathBuf, String, String)) -> Job {
        self.inside().jobs.get(key).cloned().unwrap_or(Job { allowed: AT_ONCE, ..Job::default() })
    }
}

/// One answer's view of the open project.
struct Desk<'a> {
    host: &'a Arc<Host>,
    project: Project,
    prefs: settings::Prefs,
}

impl Desk<'_> {
    fn ai(&self) -> Option<Ai> {
        self.prefs.ai.clone().filter(Ai::is_ready)
    }

    fn home(&self) -> Result<Value, String> {
        let flags = self.project.flags()?;
        let open = |f: &str| flags.iter().filter(|x| x.file == f && x.status != Status::Done).count();
        let ready = |f: &str| flags.iter().filter(|x| x.file == f && x.status == Status::Proposed).count();
        let files: Vec<Value> = self
            .project
            .files()
            .iter()
            .map(|f| {
                json!({ "file": f, "flags": open(f), "ready": ready(f),
                        "readable": Lang::from_path(Path::new(f)).is_some() })
            })
            .collect();
        Ok(json!({
            "computer": computer(),
            "project": self.project.name(),
            "language": self.prefs.language,
            "ai": self.ai().map(|a| a.name()),
            "files": files,
        }))
    }

    fn text(&self, file: &str) -> Result<String, String> {
        if !lang::is_text(Path::new(file)) {
            return Err(format!("{file} cannot be shown"));
        }
        self.project.read(file)
    }

    fn page(&self, file: &str) -> Result<Page, String> {
        let text = self.text(file)?;
        let lang = Lang::from_path(Path::new(file)).ok_or(format!("{file} cannot be put into words yet"))?;
        let reading = reader::read(&text, lang);
        let items = translate::items(&reading, &text);
        let said = reading.flat().iter().map(|(_, s)| self.prefs.book().say(&s.phrase)).collect();
        let words = self.project.words(&self.prefs.language)?.remove(file).unwrap_or_default();
        Ok(Page { text, reading, items, said, words })
    }

    fn read(&self, file: &str, again: bool, rest: bool) -> Result<Value, String> {
        if Lang::from_path(Path::new(file)).is_none() {
            return Ok(json!({ "file": file, "code": self.text(file)? }));
        }
        let page = self.page(file)?;
        let about = translate::about_key(&page.reading);
        let job = self.translate(file, &page, &about, again, rest);
        let missing = page.items.iter().filter(|i| !page.words.contains_key(&i.key)).count();
        let flags = self.project.flags()?;
        let here: Vec<_> = flags
            .iter()
            .filter(|f| f.file == file && f.status != Status::Done)
            .filter_map(|f| Some((f.locate(&page.text)?, f)))
            .collect();
        let items: Vec<Value> = page
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let mut row = json!({
                    "key": item.key, "depth": item.depth, "kind": item.kind.key(),
                    "head": item.is_heading(), "steps": item.steps,
                });
                match page.words.get(&item.key) {
                    Some(w) => {
                        row["title"] = w.title.clone().into();
                        row["say"] = w.say.clone().into();
                    }
                    None => row["parts"] = parts(&page.said[i]),
                }
                if let Some((_, f)) = here.iter().find(|(at, _)| *at == item.bytes) {
                    row["flag"] = f.id.into();
                }
                row
            })
            .collect();
        let summary = page.words.get(&about);
        let by = summary.or_else(|| page.items.iter().find_map(|i| page.words.get(&i.key))).map(|w| w.by.clone());
        Ok(json!({
            "file": file,
            "title": summary.map(|w| w.title.clone()),
            "say": summary.map(|w| w.say.clone()),
            "by": by,
            "ai": self.ai().map(|a| a.name()),
            "busy": job.busy, "done": job.done, "all": job.all, "failure": job.failure,
            "more": !job.busy && job.failure.is_none() && missing > 0 && self.ai().is_some(),
            "items": items,
        }))
    }

    /// Opening a file is all it takes to have it translated, here as in the window.
    fn translate(&self, file: &str, page: &Page, about: &str, again: bool, rest: bool) -> Job {
        let key = (self.project.root.clone(), self.prefs.language.clone(), file.to_string());
        let mut job = self.host.job(&key);
        let Some(ai) = self.ai() else { return Job::default() };
        if job.busy || (job.failure.is_some() && !again) {
            return job;
        }
        if rest {
            job.allowed += AT_ONCE;
        }
        let has = |k: &str| page.words.contains_key(k);
        // The words that are here already count, so a very long file stops at the limit.
        let left = job.allowed.saturating_sub(page.items.iter().filter(|i| has(&i.key)).count());
        let wanted = Some(about.to_string()).filter(|k| !has(k));
        let batches = translate::batches(&page.items, wanted, |i| !has(&i.key), left);
        job = Job { busy: !batches.is_empty(), done: 0, all: batches.len(), failure: None, allowed: job.allowed };
        {
            let mut i = self.host.inside();
            if i.jobs.get(&key).is_some_and(|j| j.busy) {
                return i.jobs[&key].clone();
            }
            i.jobs.insert(key.clone(), job.clone());
        }
        if job.busy {
            let host = self.host.clone();
            let project = self.project.clone();
            let tongue = Tongue { code: self.prefs.language.clone(), name: self.prefs.language_name() };
            let source = (page.text.clone(), page.reading.clone(), page.items.clone());
            let file = file.to_string();
            std::thread::spawn(move || {
                let left = Mutex::new(VecDeque::from(batches));
                std::thread::scope(|s| {
                    for _ in 0..AT_A_TIME {
                        s.spawn(|| {
                            loop {
                                let Some(batch) = left.lock().unwrap().pop_front() else { return };
                                let result = work::translate_part(&project, &file, &source, &batch, &ai, &tongue);
                                let mut i = host.inside();
                                let Some(job) = i.jobs.get_mut(&key) else { return };
                                match result {
                                    Ok(()) => job.done += 1,
                                    Err(e) => {
                                        job.failure = Some(e);
                                        left.lock().unwrap().clear();
                                    }
                                }
                            }
                        });
                    }
                });
                if let Some(job) = host.inside().jobs.get_mut(&key) {
                    job.busy = false;
                }
            });
        }
        job
    }

    fn code(&self, file: &str, key: &str) -> Result<Value, String> {
        let page = self.page(file)?;
        let item = page.items.iter().find(|i| i.key == key).ok_or("lost")?;
        Ok(json!({ "code": dedent(page.text.get(item.bytes.clone()).unwrap_or("")) }))
    }

    fn flags(&self) -> Result<Value, String> {
        let mut flags = self.project.flags()?;
        flags.sort_by_key(|f| (f.status == Status::Done, f.file.clone(), f.start, f.id));
        let mut pages: BTreeMap<String, Option<Page>> = BTreeMap::new();
        let list: Vec<Value> = flags
            .iter()
            .map(|f| {
                let page = pages.entry(f.file.clone()).or_insert_with(|| self.page(&f.file).ok()).as_ref();
                let place = page.and_then(|p| f.locate(&p.text));
                let words = page.zip(place.as_ref()).and_then(|(p, at)| {
                    let i = p.items.iter().position(|i| i.bytes == *at)?;
                    Some(p.words.get(&p.items[i].key).map_or_else(
                        || plain(&p.said[i]),
                        |w| if w.title.is_empty() { w.say.clone() } else { w.title.clone() },
                    ))
                });
                let mut out = json!({
                    "id": f.id, "file": f.file, "status": f.status.key(), "words": words, "wish": f.prompt,
                    "foreign": f.foreign, "messages": f.messages, "lost": place.is_none() && f.status != Status::Done,
                });
                if f.status == Status::Proposed
                    && let Some(c) = page.and_then(|p| work::compare(&self.project, f, &p.text, self.prefs.book()))
                {
                    let rows = |rows: &[work::Row]| -> Vec<Value> {
                        rows.iter().map(|r| r.as_ref().map_or(Value::Null, |(d, s)| json!([d, parts(s)]))).collect()
                    };
                    out["before"] = rows(&c.before).into();
                    out["after"] = rows(&c.after).into();
                    out["broken"] = c.broken.into();
                    out["unsaid"] = c.unsaid.into();
                    out["change"] = f.suggestion().into();
                    out["code"] = dedent(&c.code).into();
                }
                out
            })
            .collect();
        Ok(json!({ "flags": list, "ai": self.ai().map(|a| a.name()) }))
    }

    fn flag(&self, file: &str, key: &str, wish: &str, then: &Value) -> Result<Value, String> {
        let page = self.page(file)?;
        let item = page.items.iter().find(|i| i.key == key).ok_or("lost")?;
        let flag = self.project.add_flag(file, item.start, item.end, &page.text, item.bytes.clone())?;
        self.wish(flag.id, wish, then)
    }

    /// Writes down what someone wants, and passes it on if they said so.
    fn wish(&self, id: u32, wish: &str, then: &Value) -> Result<Value, String> {
        let wish = wish.trim().to_string();
        let ai = self.ai();
        let status = match then.as_str() {
            Some("ask") if ai.is_some() && !wish.is_empty() => Status::Working,
            Some("leave") if !wish.is_empty() => Status::Waiting,
            _ => Status::Draft,
        };
        let flag = self.project.edit_flag(id, |f| {
            if f.status != Status::Draft {
                return Err("this flag has already been sent".into());
            }
            f.prompt = wish;
            f.status = status;
            Ok(())
        })?;
        if let (Status::Working, Some(ai)) = (status, ai) {
            let (project, language) = (self.project.clone(), self.prefs.language_name());
            std::thread::spawn(move || {
                let result = project
                    .read(&flag.file)
                    .and_then(|source| work::answer_flag(&project, &flag, &source, &ai, &language));
                if let Err(e) = result {
                    // The phone shows this next to the wish, which is a draft again.
                    let _ = project.edit_flag(flag.id, |f| {
                        if f.status == Status::Working {
                            f.status = Status::Draft;
                        }
                        f.messages.push(crate::store::Message { from: ai.name(), text: e });
                        Ok(())
                    });
                }
            });
        }
        Ok(json!({ "id": id }))
    }

    /// `shown` names the suggestion on the phone's screen. Older apps do not send it.
    fn accept(&self, id: u32, shown: Option<&str>) -> Result<Value, String> {
        work::accept(&self.project, id, shown)?;
        Ok(json!({ "ok": true }))
    }

    fn change(&self, id: u32, edit: impl FnOnce(&mut Flag)) -> Result<Value, String> {
        self.project.edit_flag(id, |f| {
            edit(f);
            Ok(())
        })?;
        Ok(json!({ "ok": true }))
    }
}

struct Page {
    text: String,
    reading: Reading,
    items: Vec<Item>,
    said: Vec<Vec<Span>>,
    words: BTreeMap<String, Words>,
}

/// A sentence with the names, values and code in it marked.
fn parts(spans: &[Span]) -> Value {
    spans
        .iter()
        .map(|s| {
            let role = match s.role {
                Role::Plain => "",
                Role::Name => "name",
                Role::Value => "value",
                Role::Code => "code",
            };
            json!([s.text, role])
        })
        .collect()
}

fn problem(kind: &str, why: impl ToString) -> Value {
    json!({ "problem": kind, "why": why.to_string() })
}

/// This computer's own name, so that a phone can say what it is linked to.
fn computer() -> String {
    let named = std::env::var("COMPUTERNAME").ok().or_else(|| std::fs::read_to_string("/etc/hostname").ok());
    named.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "PC".into())
}

fn stamp(v: &Value) -> String {
    use sha2::Digest;
    hex(&sha2::Sha256::digest(v.to_string().as_bytes())[..12])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key(text: &str) -> Option<SecretKey> {
    let bytes: Option<Vec<u8>> =
        (0..text.len() / 2).map(|i| u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
    Some(SecretKey::from_bytes(&bytes?.try_into().ok()?))
}

/// Compares without stopping at the first difference, so timing gives nothing away.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// `vibelens phone`: links and serves a phone without a window.
pub fn run(folder: &Path) -> Result<(), String> {
    let project = Project::open(folder)?;
    let host = Host::new(Reach::Anywhere, || {});
    host.set_folder(&project.root);
    host.switch_on();
    println!("Getting ready. This needs the internet.");
    let mut shown = None;
    let mut known = Host::phones().len();
    loop {
        match host.state() {
            State::Failed(e) => return Err(e),
            State::Ready => {
                let invite = host.invite().map(|i| i.text());
                if Host::phones().len() > known {
                    println!("A phone is linked.");
                }
                known = Host::phones().len();
                if invite != shown {
                    if let Some(text) = &invite {
                        let code = qrcode::QrCode::new(text).map_err(|e| e.to_string())?;
                        println!("{}", picture(&code));
                        println!("Scan this with VibeLens on your phone, or paste this text there:\n{text}\n");
                        println!("It works once. Press Ctrl+C to stop.");
                    }
                    shown = invite;
                }
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A QR code in a terminal, two rows of dots per line.
fn picture(code: &qrcode::QrCode) -> String {
    let (w, dots) = (code.width() as i32, code.to_colors());
    let dark = |x: i32, y: i32| {
        (0..w).contains(&x) && (0..w).contains(&y) && dots[(y * w + x) as usize] == qrcode::Color::Dark
    };
    let mut out = String::new();
    for y in (-2..w + 2).step_by(2) {
        for x in -2..w + 2 {
            // Drawn light on dark, because most terminals are dark.
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (false, false) => '█',
                (false, true) => '▀',
                (true, false) => '▄',
                (true, true) => ' ',
            });
        }
        out.push('\n');
    }
    out
}
