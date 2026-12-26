//! Signs a release of VibeLens and publishes it.
//!
//! The secret key stays on the owner's computer, locked with a password. GitHub never has it, so
//! someone who takes over the GitHub account still cannot send an update to anyone.

use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKey, SecretKeyBox};
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const REPO: &str = "Awperati/vibelens";
const PUBLIC: &str = "signing/key.pub";
const SHORTEST: usize = 12;
const HELP: &str = "\
Run this in the VibeLens folder.

  vibelens-sign new-key          make the key that signs updates (once)
  vibelens-sign release 0.3.0    check, sign and publish the draft of a version";

type Result<T> = std::result::Result<T, String>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new-key"] => new_key(),
        ["release", version] => release(version.trim_start_matches('v')),
        _ => Err(HELP.into()),
    };
    if let Err(e) = done {
        eprintln!("\n{e}");
        std::process::exit(1);
    }
}

fn secret_file() -> Result<PathBuf> {
    let home = std::env::var_os("VIBELENS_SIGNING").map(PathBuf::from);
    let home = home.or_else(|| dirs::data_dir().map(|d| d.join("vibelens-signing"))).ok_or("no home folder")?;
    Ok(home.join("secret.key"))
}

fn new_key() -> Result<()> {
    let file = secret_file()?;
    if !Path::new(PUBLIC).exists() {
        return Err(HELP.into());
    }
    if file.exists() {
        return Err(format!("There is a key already: {}\nNothing was changed.", file.display()));
    }
    println!("This makes the key that signs VibeLens updates.");
    println!("Choose a password of at least {SHORTEST} characters. It is not shown while you type.\n");
    let password = hidden("Password: ")?;
    if password.chars().count() < SHORTEST {
        return Err(format!("That is shorter than {SHORTEST} characters. Nothing was changed."));
    }
    if hidden("Again: ")? != password {
        return Err("The two were different. Nothing was changed.".into());
    }
    let (public, secret) = make(password)?;
    save_secret(&file, &secret)?;
    fs::write(PUBLIC, public).map_err(|e| format!("{PUBLIC}: {e}"))?;
    println!("\nDone. The secret key is here:\n  {}\n", file.display());
    println!("Copy that file to a USB stick, and keep the password in a password manager.");
    println!("Without both, copies of VibeLens that people have can never update themselves again.");
    Ok(())
}

fn make(password: String) -> Result<(String, String)> {
    let pair = KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, Some(password)).map_err(text)?;
    let secret = pair.sk.to_box(Some("VibeLens: keep this file secret")).map_err(text)?.into_string();
    Ok((format!("{}\n", pair.pk.to_base64()), secret))
}

fn save_secret(file: &Path, secret: &str) -> Result<()> {
    let fail = |e: std::io::Error| format!("{}: {e}", file.display());
    fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(fail)?;
    let mut how = OpenOptions::new();
    how.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut how, 0o600);
    let mut out = how.open(file).map_err(fail)?;
    out.write_all(secret.as_bytes()).and_then(|()| out.sync_all()).map_err(fail)
}

fn release(version: &str) -> Result<()> {
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(HELP.into());
    }
    let tag = format!("v{version}");
    let commit = say("git", &["rev-parse", "--verify", &format!("refs/tags/{tag}^{{commit}}")])
        .map_err(|e| format!("This folder does not know version {version}.\n{e}"))?;
    println!("Version {version} is {}", say("git", &["log", "-1", "--format=%h, %ad: %s", &commit])?);

    // The copies in this release must trust this key, or they could never update again.
    let public = say("git", &["show", &format!("{commit}:{PUBLIC}")])?;
    let public = PublicKey::from_base64(&public).map_err(|_| format!("Version {version} has no key in {PUBLIC}."))?;

    let about = gh(&["release", "view", &tag, "-R", REPO, "--json", "isDraft"])?;
    if serde_json::from_str::<Value>(&about).map_err(text)?["isDraft"] != true {
        return Err(format!("Version {version} is already published. Nothing was changed."));
    }

    let folder = tempfile::tempdir().map_err(text)?;
    let place = folder.path().to_string_lossy().into_owned();
    println!("Downloading the files that GitHub built");
    gh(&["release", "download", &tag, "-R", REPO, "-D", &place, "-p", "VibeLens-*"])?;
    let mut files: Vec<PathBuf> = fs::read_dir(folder.path())
        .map_err(text)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_none_or(|e| e != "minisig"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("Version {version} has no files yet."));
    }
    let (workflow, from) = (format!("{REPO}/.github/workflows/release.yml"), format!("refs/tags/{tag}"));
    for f in &files {
        // Someone could have swapped a file of the draft. GitHub's proof says what it was built from.
        let file = f.to_string_lossy();
        #[rustfmt::skip]
        gh(&["attestation", "verify", &file, "--repo", REPO, "--signer-workflow", &workflow,
            "--source-digest", &commit, "--source-ref", &from, "--deny-self-hosted-runners"])
            .map_err(|e| format!("{} was not built from this version. Do not publish it.\n{e}", name(f)))?;
        println!("  {} was built from this version", name(f));
    }

    let file = secret_file()?;
    let secret = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let key = open(&secret, hidden("\nPassword of the signing key: ")?)?;
    let mut upload = vec!["release".to_string(), "upload".into(), tag.clone(), "-R".into(), REPO.into()];
    upload.push("--clobber".into());
    for f in &files {
        let signed = sign(&key, &public, fs::File::open(f).map_err(text)?, version, &name(f))?;
        let beside = format!("{}.minisig", f.display());
        fs::write(&beside, signed).map_err(text)?;
        upload.push(beside);
    }
    gh(&upload.iter().map(String::as_str).collect::<Vec<_>>())?;
    println!("Signed {} files.\n", files.len());

    print!("Publish version {version} for everyone now? Type yes: ");
    std::io::stdout().flush().map_err(text)?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(text)?;
    if answer.trim() != "yes" {
        println!("Not published. It is still a draft.");
        return Ok(());
    }
    gh(&["release", "edit", &tag, "-R", REPO, "--draft=false", "--latest"])?;
    println!("Published: https://github.com/{REPO}/releases/tag/{tag}");
    Ok(())
}

fn open(secret: &str, password: String) -> Result<SecretKey> {
    let secret = SecretKeyBox::from_string(secret).map_err(text)?;
    secret.into_secret_key(Some(password)).map_err(|_| "That is not the password. Nothing was signed.".into())
}

/// The signature also covers the version and the name. An old file, or one for another system,
/// can therefore not be passed off as a new one. `src/update.rs` expects these exact words.
fn sign(key: &SecretKey, public: &PublicKey, file: impl Read, version: &str, name: &str) -> Result<String> {
    let what = format!("vibelens {version} {name}");
    minisign::sign(Some(public), key, file, Some(&what), Some("VibeLens")).map(|s| s.to_string()).map_err(text)
}

fn name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn text(e: impl ToString) -> String {
    e.to_string()
}

fn hidden(question: &str) -> Result<String> {
    rpassword::prompt_password(question).map_err(|e| format!("Run this in a terminal: {e}"))
}

fn gh(args: &[&str]) -> Result<String> {
    let own = dirs::home_dir().map(|h| h.join(".local/bin/gh")).filter(|p| p.is_file());
    say("gh", args).or_else(|e| match own {
        Some(p) if e.starts_with("gh is missing") => say(&p.to_string_lossy(), args),
        _ => Err(e),
    })
}

fn say(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program).args(args).output().map_err(|e| format!("{program} is missing: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_covers_the_file_its_name_and_its_version() {
        let (public, secret) = make("only for this test".into()).unwrap();
        assert!(open(&secret, "something else".into()).is_err());
        let key = open(&secret, "only for this test".into()).unwrap();
        let mine = PublicKey::from_base64(public.trim()).unwrap();
        let signed = sign(&key, &mine, &b"program"[..], "0.3.0", "VibeLens-a").unwrap();

        // Read back with the library that VibeLens itself uses.
        let theirs = minisign_verify::PublicKey::from_base64(public.trim()).unwrap();
        let read = minisign_verify::Signature::decode(&signed).unwrap();
        assert_eq!(read.trusted_comment(), "vibelens 0.3.0 VibeLens-a");
        assert!(theirs.verify(b"program", &read, false).is_ok());
        assert!(theirs.verify(b"Program", &read, false).is_err());
        let other = minisign_verify::Signature::decode(&signed.replace("0.3.0", "9.9.9")).unwrap();
        assert!(theirs.verify(b"program", &other, false).is_err());

        let (stranger, _) = make("only for this test".into()).unwrap();
        assert!(sign(&key, &PublicKey::from_base64(stranger.trim()).unwrap(), &b"x"[..], "1", "a").is_err());
    }

    #[test]
    fn a_secret_key_is_private_and_never_overwritten() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("in/secret.key");
        save_secret(&file, "one").unwrap();
        assert!(save_secret(&file, "two").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "one");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
    }
}
