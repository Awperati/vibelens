//! Choices that belong to the person, not to a project. Kept in one file on this computer.

use crate::ai::Ai;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountKind {
    GitHub,
    HuggingFace,
    /// A name on this computer, with no website behind it.
    Local,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub kind: AccountKind,
    pub name: String,
}

impl Account {
    pub fn new(kind: AccountKind, name: &str) -> Self {
        Self { kind, name: name.trim().to_string() }
    }

    fn id(&self) -> String {
        let kind = match self.kind {
            AccountKind::GitHub => "github",
            AccountKind::HuggingFace => "huggingface",
            AccountKind::Local => "local",
        };
        format!("{kind}:{}", self.name)
    }
}

/// What one person picked. Everyone who uses this computer can have their own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    /// A code from `locales/`, or the name of any other language.
    pub language: String,
    #[serde(default)]
    pub ai: Option<Ai>,
    /// The first question, "which AI?", has been answered. "None" is an answer too.
    #[serde(default)]
    pub asked: bool,
    #[serde(default)]
    pub dark: Option<bool>,
    #[serde(default)]
    pub folder: Option<PathBuf>,
    /// A GitHub key, only if one was typed here.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub github: String,
    /// Show files as they are on disk instead of by topic with plain names.
    #[serde(default)]
    pub real_names: bool,
    /// A map with light and movement instead of a calm one.
    #[serde(default)]
    pub quality: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        let system = sys_locale::get_locale().unwrap_or_default().to_lowercase();
        let code = system.split(['-', '_']).next().unwrap_or("en").to_string();
        let language = if crate::words::built_in().contains_key(&code) { code } else { "en".into() };
        Self {
            language,
            ai: None,
            asked: false,
            dark: None,
            folder: None,
            github: String::new(),
            real_names: false,
            quality: false,
        }
    }
}

impl Prefs {
    /// The language's own name, for telling an AI which one to write in.
    pub fn language_name(&self) -> String {
        crate::words::built_in().get(&self.language).map_or(self.language.clone(), |b| b.name.clone())
    }

    /// Buttons and offline sentences fall back to English for languages without a phrasebook.
    pub fn book(&self) -> &'static crate::words::Phrasebook {
        crate::words::built_in().get(&self.language).unwrap_or_else(|| crate::words::english())
    }
}

const GUEST: &str = "guest";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Who is using VibeLens now. `None` means no account.
    #[serde(default)]
    pub account: Option<Account>,
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub prefs: BTreeMap<String, Prefs>,
    /// Do not look for new versions. This belongs to the computer, not to a person.
    #[serde(default)]
    pub no_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let prefs = BTreeMap::from([(GUEST.to_string(), Prefs::default())]);
        Self { account: None, accounts: vec![], prefs, no_updates: false }
    }
}

impl Settings {
    fn id(&self) -> String {
        self.account.as_ref().map_or(GUEST.into(), Account::id)
    }

    pub fn prefs(&self) -> Prefs {
        self.prefs.get(&self.id()).cloned().unwrap_or_default()
    }

    pub fn prefs_mut(&mut self) -> &mut Prefs {
        self.prefs.entry(self.id()).or_default()
    }

    /// Someone new starts with the settings that were in use, so nothing is asked twice.
    pub fn sign_in(&mut self, who: Account) {
        let now = self.prefs();
        self.prefs.entry(who.id()).or_insert(now);
        if !self.accounts.contains(&who) {
            self.accounts.push(who.clone());
        }
        self.account = Some(who);
    }

    pub fn sign_out(&mut self) {
        self.account = None;
    }

    /// Removes an account and everything kept for it, keys included.
    pub fn forget(&mut self, who: &Account) {
        self.accounts.retain(|a| a != who);
        self.prefs.remove(&who.id());
        if self.account.as_ref() == Some(who) {
            self.account = None;
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tests run side by side, and each has settings of its own.
    pub(crate) static TEST_FOLDER: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// `VIBELENS_CONFIG` moves the settings, for tests and portable installs.
pub fn folder() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(f) = TEST_FOLDER.with_borrow(Clone::clone) {
        return Some(f);
    }
    let own = || match cfg!(test) {
        // Tests never touch the settings of whoever runs them.
        true => Some(std::env::temp_dir().join("vibelens-tests")),
        false => Some(dirs::config_dir()?.join("vibelens")),
    };
    std::env::var_os("VIBELENS_CONFIG").map(PathBuf::from).or_else(own)
}

fn path(name: &str) -> Result<PathBuf, String> {
    Ok(folder().ok_or("this computer has no settings folder")?.join(name))
}

const SETTINGS: &str = "settings.json";

pub fn modified() -> Option<SystemTime> {
    fs::metadata(path(SETTINGS).ok()?).ok()?.modified().ok()
}

pub fn load() -> Result<Settings, String> {
    load_file(SETTINGS)
}

/// Settings that cannot be understood are kept under another name, because every later choice
/// would fail as well. Gives that name.
pub fn load_or_set_aside() -> Result<(Settings, Option<PathBuf>), String> {
    let path = path(SETTINGS)?;
    let text = match fs::read(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Settings::default(), None)),
        Err(e) => return Err(format!("{SETTINGS}: {e}")),
    };
    if let Ok(s) = serde_json::from_slice(&text) {
        return Ok((s, None));
    }
    let free = (1..).map(|n| path.with_file_name(format!("settings-damaged-{n}.json"))).find(|p| !p.exists());
    let aside = free.ok_or(SETTINGS)?;
    fs::rename(&path, &aside).map_err(|e| format!("{SETTINGS}: {e}"))?;
    Ok((Settings::default(), Some(aside)))
}

/// Loads, changes and saves the settings while no one else can touch them. The window and
/// `vibelens setup` may both be running.
pub fn change(edit: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
    change_file(SETTINGS, edit)
}

/// Known only to this computer. It proves that a request was written here.
pub(crate) fn secret() -> &'static str {
    #[derive(Default, Serialize, Deserialize)]
    struct Secret(String);
    static SECRET: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SECRET.get_or_init(|| {
        if cfg!(test) {
            return "test".into();
        }
        let mut bytes = [0u8; 32];
        // Without chance there is no secret, and then nothing counts as written here.
        let fresh = getrandom::fill(&mut bytes).map(|()| crate::account::base64url(&bytes)).unwrap_or_default();
        let kept = change_file("flag-secret.json", |s: &mut Secret| {
            if s.0.is_empty() {
                s.0 = fresh.clone();
            }
        });
        kept.map_or(fresh, |s| s.0)
    })
}

pub(crate) fn load_file<T: DeserializeOwned + Default>(name: &str) -> Result<T, String> {
    match fs::read_to_string(path(name)?) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("{name}: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(format!("{name}: {e}")),
    }
}

pub(crate) fn change_file<T>(name: &str, edit: impl FnOnce(&mut T)) -> Result<T, String>
where
    T: DeserializeOwned + Serialize + Default,
{
    let fail = |e: std::io::Error| format!("{name}: {e}");
    let path = path(name)?;
    let dir = path.parent().ok_or("no settings folder")?;
    fs::create_dir_all(dir).map_err(fail)?;
    let lock = File::create(dir.join(".lock")).map_err(fail)?;
    lock.lock().map_err(fail)?;
    let mut data: T = load_file(name)?;
    edit(&mut data);
    let fresh = dir.join(format!(".{name}.new"));
    let _ = fs::remove_file(&fresh);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        // There may be keys inside, so only the owner may read it.
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&fresh).map_err(fail)?;
    file.write_all(serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?.as_bytes()).map_err(fail)?;
    file.sync_all().map_err(fail)?;
    fs::rename(&fresh, &path).map_err(fail)?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_keep_their_own_choices() {
        let mut s = Settings::default();
        s.prefs_mut().language = "es".into();
        let ada = Account::new(AccountKind::Local, " Ada ");
        s.sign_in(ada.clone());
        assert_eq!(s.prefs().language, "es");
        s.prefs_mut().language = "ja".into();
        s.sign_out();
        assert_eq!(s.prefs().language, "es");
        s.sign_in(ada.clone());
        assert_eq!(s.prefs().language, "ja");
        s.forget(&ada);
        assert_eq!((s.account.is_none(), s.accounts.len(), s.prefs.len()), (true, 0, 1));
    }
}
