//! Keeps the program up to date with the releases on GitHub.
//!
//! A new version is downloaded beside the old one, its signature is checked, and it is started
//! once. Only then does it take the old one's place. The next start is the new one.
//!
//! Releases are signed on the owner's own computer (see `signing`). GitHub does not have the secret
//! key, so taking over the GitHub account is not enough to send anyone an update.

use crate::ai::web;
use crate::github::{API, get};
use minisign_verify::{PublicKey, Signature};
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const REPO: &str = "Awperati/vibelens";
pub const PAGE: &str = "https://github.com/Awperati/vibelens/releases/latest";
pub const NOW: &str = env!("CARGO_PKG_VERSION");
/// Someone may keep the window open for days.
pub const AGAIN: Duration = Duration::from_secs(6 * 60 * 60);
/// The public half of the key that signs releases. Empty in a copy that has none.
const KEY: &str = include_str!("../signing/key.pub");
const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// Many times what VibeLens needs. Anything larger is a mistake.
const MOST: u64 = 400 * 1024 * 1024;
const LONGEST_SIGNATURE: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The file for this computer.
    file: Option<File>,
}

#[derive(Clone, Debug, PartialEq)]
struct File {
    name: String,
    address: String,
    signature: String,
}

/// The program file that can be replaced. `None` for a copy that someone built or installed
/// another way, or that cannot check signatures. It is then left alone.
pub fn place() -> Option<PathBuf> {
    PublicKey::from_base64(KEY.trim()).ok()?;
    let me = std::env::current_exe().ok()?;
    if cfg!(target_os = "linux") {
        // An AppImage that was started from another one also sees that one's address.
        let inside = PathBuf::from(std::env::var_os("APPDIR")?);
        let file = PathBuf::from(std::env::var_os("APPIMAGE")?);
        return (me.starts_with(inside) && file.is_file()).then_some(file);
    }
    (cfg!(windows) && option_env!("VIBELENS_OFFICIAL").is_some()).then_some(me)
}

fn file_name() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("VibeLens-linux-x86_64.AppImage"),
        ("windows", "x86_64") => Some("VibeLens-windows-x86_64.exe"),
        _ => None,
    }
}

fn number(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// The newest release, if it is newer than `now`.
pub fn newer(now: &str) -> Result<Option<Release>, String> {
    Ok(read(&get(&format!("{API}/repos/{REPO}/releases/latest"), None)?, now, file_name()))
}

fn read(release: &Value, now: &str, name: Option<&str>) -> Option<Release> {
    let version = release["tag_name"].as_str()?.trim_start_matches('v').to_string();
    if number(&version)? <= number(now)? {
        return None;
    }
    let ours = format!("https://github.com/{REPO}/releases/download/");
    let address = |name: &str| {
        let file = release["assets"].as_array()?.iter().find(|a| a["name"] == name)?;
        file["browser_download_url"].as_str().filter(|u| u.starts_with(&ours)).map(str::to_string)
    };
    let file = name.and_then(|n| {
        Some(File { name: n.into(), address: address(n)?, signature: address(&format!("{n}.minisig"))? })
    });
    Some(Release { version, file })
}

/// Puts a release in the place of the program file `place`.
pub fn bring(release: &Release, place: &Path) -> Result<(), String> {
    let file = release.file.as_ref().ok_or("this release has no signed file for this computer")?;
    let mut signature = String::new();
    let from = fetch(&file.signature, LONGEST_SIGNATURE)?;
    from.reader().read_to_string(&mut signature).map_err(|e| format!("GitHub: {e}"))?;
    put(fetch(&file.address, MOST)?.reader(), &signature, KEY, &file.name, &release.version, place)
}

fn fetch(address: &str, most: u64) -> Result<ureq::BodyWithConfig<'static>, String> {
    let reply =
        web(PATIENCE).get(address).header("User-Agent", "VibeLens").call().map_err(|e| format!("GitHub: {e}"))?;
    if !reply.status().is_success() {
        return Err(format!("GitHub {}", reply.status().as_u16()));
    }
    Ok(reply.into_body().into_with_config().limit(most))
}

fn put(mut from: impl Read, signature: &str, key: &str, name: &str, version: &str, place: &Path) -> Result<(), String> {
    let unsigned = |_| "the new version is not signed by the makers of VibeLens, so it was thrown away".to_string();
    let key = PublicKey::from_base64(key.trim()).map_err(unsigned)?;
    let signature = Signature::decode(signature).map_err(unsigned)?;
    let mut check = key.verify_stream(&signature).map_err(unsigned)?;
    let folder = place.parent().ok_or("the program has no folder")?;
    let fail = |e: std::io::Error| format!("{}: {e}", folder.display());
    // In the same folder, so that taking the place is one step that cannot end halfway.
    let ending = if cfg!(windows) { ".exe" } else { "" };
    let mut fresh =
        tempfile::Builder::new().prefix(".vibelens-new-").suffix(ending).tempfile_in(folder).map_err(fail)?;
    let mut part = vec![0; 1 << 16];
    loop {
        let n = from.read(&mut part).map_err(|e| format!("GitHub: {e}"))?;
        if n == 0 {
            break;
        }
        check.update(&part[..n]);
        fresh.write_all(&part[..n]).map_err(fail)?;
    }
    check.finalize().map_err(unsigned)?;
    // Signed, but perhaps an old version under a new number.
    if signature.trusted_comment() != format!("vibelens {version} {name}") {
        return Err(format!("the file is not version {version}, so it was thrown away"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(place).map_err(fail)?.permissions().mode();
        fresh.as_file().set_permissions(fs::Permissions::from_mode(mode | 0o111)).map_err(fail)?;
    }
    fresh.as_file().sync_all().map_err(fail)?;
    // A file that is still open for writing cannot be started.
    let fresh = fresh.into_temp_path();
    let says = version_of(&fresh)?;
    if says != format!("vibelens {version}") {
        return Err(format!("the new version does not start here: {says}"));
    }
    if cfg!(windows) {
        // Windows lets a running program be renamed, but not replaced.
        let old = old(place);
        let _ = fs::remove_file(&old);
        fs::rename(place, &old).map_err(fail)?;
        if let Err(e) = fresh.persist(place) {
            fs::rename(&old, place).map_err(fail)?;
            return Err(fail(e.error));
        }
        return Ok(());
    }
    fresh.persist(place).map_err(|e| fail(e.error))
}

fn old(place: &Path) -> PathBuf {
    place.with_extension("old.exe")
}

/// Removes what the last update left behind.
pub fn tidy(place: &Path) {
    if cfg!(windows) {
        let _ = fs::remove_file(old(place));
    }
}

/// What a program file says when it is asked for its version.
fn version_of(file: &Path) -> Result<String, String> {
    let fail = |e: std::io::Error| format!("the new version does not start here: {e}");
    let mut child = Command::new(file)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(fail)?;
    let begun = Instant::now();
    while child.try_wait().map_err(fail)?.is_none() {
        if begun.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("the new version does not start here: it gave no answer".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut said = String::new();
    child.stdout.take().ok_or("no answer")?.take(1000).read_to_string(&mut said).map_err(fail)?;
    Ok(said.trim().to_string())
}

/// Starts the program again, which is then the new version.
pub fn start(place: &Path) -> Result<(), String> {
    Command::new(place).spawn().map(drop).map_err(|e| format!("{}: {e}", place.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, address: &str) -> Value {
        serde_json::json!({ "tag_name": tag, "assets": [
            { "name": "mine", "browser_download_url": address },
            { "name": "mine.minisig", "browser_download_url": format!("{address}.minisig") },
            { "name": "unsigned", "browser_download_url": address },
        ]})
    }

    #[test]
    fn only_a_newer_release_counts() {
        let good = "https://github.com/Awperati/vibelens/releases/download/v0.10.0/mine";
        let look = |tag, now| read(&release(tag, good), now, Some("mine"));
        let file = File { name: "mine".into(), address: good.into(), signature: format!("{good}.minisig") };
        assert_eq!(look("v0.10.0", "0.9.9").unwrap().file, Some(file));
        for (tag, now) in [("v0.1.0", "0.1.0"), ("v0.1.0", "0.2.0"), ("nightly", "0.1.0"), ("v0.2.0-beta", "0.1.0")] {
            assert_eq!(look(tag, now), None, "{tag} after {now}");
        }
        // A file from anywhere else, one for another computer, or one without a signature is not taken.
        let file = |address, name| read(&release("v1.0.0", address), "0.1.0", name).unwrap().file;
        assert_eq!(file("https://example.com/mine", Some("mine")), None);
        assert_eq!(file(good, None), None);
        assert_eq!(file(good, Some("unsigned")), None);
    }

    #[test]
    fn the_key_in_this_folder_is_none_or_a_real_one() {
        assert!(KEY.trim().is_empty() || PublicKey::from_base64(KEY.trim()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_new_version_takes_the_place_only_if_it_is_signed_and_starts() {
        use minisign::{KeyAlgorithm, KeyPair};
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let place = home.path().join("VibeLens");
        fs::write(&place, "old").unwrap();
        fs::set_permissions(&place, fs::Permissions::from_mode(0o755)).unwrap();

        let ours = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let stranger = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
        let key = ours.pk.to_base64();
        let sign = |by: &KeyPair, file: &str, what: &str| {
            minisign::sign(None, &by.sk, file.as_bytes(), Some(what), None).unwrap().to_string()
        };
        let good = "#!/bin/sh\necho vibelens 9.0.0\n";
        let broken = "#!/bin/sh\nexit 1\n";
        let bad = "#!/bin/sh\ntouch \"$0.ran\"; echo vibelens 9.0.0\n";
        let right = sign(&ours, good, "vibelens 9.0.0 mine");
        let put = |file: &str, signature: &str, key: &str, version: &str| {
            put(file.as_bytes(), signature, key, "mine", version, &place)
        };

        for (file, signature, key, version, why) in [
            (bad, &right, key.as_str(), "9.0.0", "not signed"),
            (bad, &sign(&stranger, bad, "vibelens 9.0.0 mine"), &key, "9.0.0", "not signed"),
            (bad, &right.replace("9.0.0", "9.1.0"), &key, "9.1.0", "not signed"),
            (bad, &String::new(), &key, "9.0.0", "not signed"),
            (good, &right, "", "9.0.0", "not signed"),
            (good, &right.replace("9.0.0", "9.1.0"), &key, "9.1.0", "not signed"),
            (good, &right, &key, "9.1.0", "not version 9.1.0"),
            (good, &sign(&ours, good, "vibelens 9.0.0 other"), &key, "9.0.0", "not version 9.0.0"),
            (broken, &sign(&ours, broken, "vibelens 9.0.0 mine"), &key, "9.0.0", "does not start"),
        ] {
            let said = put(file, signature, key, version).unwrap_err();
            assert!(said.contains(why), "{said}, not {why}");
            assert_eq!(fs::read_to_string(&place).unwrap(), "old");
            assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1, "something was left behind or was started");
        }

        put(good, &right, &key, "9.0.0").unwrap();
        assert_eq!(version_of(&place).unwrap(), "vibelens 9.0.0");
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1, "something was left behind");
    }
}
