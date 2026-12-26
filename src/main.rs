#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vibelens::{lang::Lang, mcp, phone, reader, settings, setup, store::Project, words};

const HELP: &str = "\
VibeLens reads your code back to you in plain words.

vibelens [folder]                 open the window
vibelens read <file> [language]   print a file in simple sentences, without AI
vibelens mcp [folder]             serve a project to an AI app over MCP
vibelens phone [folder]           let a phone connect, without opening the window
vibelens setup                    choose an AI from the terminal";

/// A window program on Windows has no terminal of its own, so it borrows the one it was started from.
#[cfg(windows)]
fn use_terminal() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
    // SAFETY: both calls only look up or attach a console. Output that is already piped stays as it is.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    use_terminal();
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // Folder names need not be readable text.
    if let [folder] = &args[..]
        && folder.to_str().is_none()
        && Path::new(folder).is_dir()
    {
        return done(window(Some(folder.into())));
    }
    let args: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => window(None),
        ["-h" | "--help"] => say(HELP),
        ["-V" | "--version"] => say(&format!("vibelens {}", env!("CARGO_PKG_VERSION"))),
        ["read", file] => read(file, None),
        ["read", file, language] => read(file, Some(language)),
        ["mcp"] => serve("."),
        ["mcp", folder] => serve(folder),
        ["phone"] => phone::run(Path::new(".")),
        ["phone", folder] => phone::run(Path::new(folder)),
        ["setup", ..] => setup::run(&args[1..]),
        [folder] if Path::new(folder).is_dir() => window(Some(folder.into())),
        _ => Err(format!("Not understood.\n\n{HELP}")),
    };
    done(result)
}

fn done(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn say(text: &str) -> Result<(), String> {
    writeln!(std::io::stdout(), "{text}").map_err(|e| e.to_string())
}

fn window(folder: Option<PathBuf>) -> Result<(), String> {
    vibelens::app::run(folder)
}

fn serve(folder: &str) -> Result<(), String> {
    let project = Project::open(Path::new(folder))?;
    mcp::serve(&project, std::io::stdin().lock(), std::io::stdout().lock()).map_err(|e| e.to_string())
}

fn read(file: &str, language: Option<&str>) -> Result<(), String> {
    let lang = Lang::from_path(Path::new(file)).ok_or(format!("{file} cannot be put into words yet"))?;
    let source = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let prefs = settings::load()?.prefs();
    let code = language.unwrap_or(&prefs.language);
    let book = words::built_in().get(code).ok_or_else(|| {
        let known: Vec<&str> = words::built_in().keys().map(String::as_str).collect();
        format!("Simple sentences exist in: {}", known.join(", "))
    })?;
    let lines = reader::read(&source, lang)
        .flat()
        .iter()
        .map(|(depth, s)| format!("{:>4}  {}{}", s.start, "  ".repeat(*depth), words::quoted(&book.say(&s.phrase))))
        .collect::<Vec<_>>();
    say(&lines.join("\n"))
}
