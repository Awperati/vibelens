//! Translates files with the AI from your settings and prints code and words side by side.
//! Made for judging how well an AI does:
//!
//!     cargo run --example translate -- path/to/project file.gd other.cs

use std::path::Path;
use vibelens::lang::Lang;
use vibelens::store::Project;
use vibelens::work::{self, Tongue};
use vibelens::{reader, settings, translate};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (folder, files) = args.split_first().ok_or("say which project and which files")?;
    let project = Project::open(Path::new(folder))?;
    let prefs = settings::load()?.prefs();
    let ai = prefs.ai.clone().ok_or("choose an AI in VibeLens first")?;
    let tongue = Tongue { code: prefs.language.clone(), name: prefs.language_name() };
    for file in files {
        let text = project.read(file)?;
        let lang = Lang::from_path(Path::new(file)).ok_or("not a file that can be read")?;
        let reading = reader::read(&text, lang);
        let items = translate::items(&reading, &text);
        let about = translate::about_key(&reading);
        let batches = translate::batches(&items, Some(about.clone()), |_| true, translate::AT_ONCE);
        let source = (text, reading, items);
        for batch in &batches {
            work::translate_part(&project, file, &source, batch, &ai, &tongue)?;
        }
        let words = project.words(&tongue.code)?.remove(file).unwrap_or_default();
        println!("## {file}\n");
        if let Some(w) = words.get(&about) {
            println!("Whole file: {}: {}\n", w.title, w.say);
        }
        for (n, item) in source.2.iter().enumerate() {
            let code = source.0[item.bytes.clone()].lines().next().unwrap_or("").trim();
            match words.get(&item.key) {
                Some(w) => println!("{}. line {}: `{code}`\n   {}: {}", n + 1, item.start, w.title, w.say),
                None => println!("{}. line {}: `{code}`\n   (no translation)", n + 1, item.start),
            }
        }
        println!();
    }
    Ok(())
}
