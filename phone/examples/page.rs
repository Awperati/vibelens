//! Shows the phone's screens in a browser, for working on them without a phone.
//!
//!     cargo run -p vibelens-phone --example page -- <folder to remember the link in>

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use vibelens_phone::{Local, PAGE, Reach};

fn answer(mut stream: TcpStream, local: &Local) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? <= 2 {
            break;
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let (kind, reply) = if first.starts_with("POST /ask ") {
        ("application/json", local.ask(&String::from_utf8_lossy(&body)))
    } else {
        ("text/html; charset=utf-8", PAGE.to_string())
    };
    write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\r\n{reply}", reply.len())
}

fn main() -> Result<(), String> {
    let folder = std::env::args().nth(1).ok_or("Which folder should remember the link?")?;
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let local = Arc::new(Local::new(folder.as_ref(), Reach::Anywhere)?);
    let listener = TcpListener::bind("127.0.0.1:8317").map_err(|e| e.to_string())?;
    println!("http://127.0.0.1:8317");
    for stream in listener.incoming().flatten() {
        let local = local.clone();
        std::thread::spawn(move || answer(stream, &local));
    }
    Ok(())
}
