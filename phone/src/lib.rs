//! How a phone and a computer running VibeLens find each other and talk.
//!
//! The computer shows an [`Invite`] as a QR code. The phone scans it, proves that it did,
//! and is remembered by its key from then on. Every message is one JSON question and one
//! JSON answer on a stream of its own, encrypted between the two devices.

mod local;

#[cfg(target_os = "android")]
mod android;

pub use iroh;
pub use local::Local;

use iroh::endpoint::{Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::timeout;

pub const PROTOCOL: &[u8] = b"vibelens/phone/1";

/// The screens of the phone, one page that is part of the program.
pub const PAGE: &str = include_str!("page.html");

const LONGEST_QUESTION: usize = 64 * 1024;
const LONGEST_ANSWER: usize = 16 * 1024 * 1024;
const PATIENCE_TO_CONNECT: Duration = Duration::from_secs(15);
const PATIENCE_TO_ANSWER: Duration = Duration::from_secs(8);

/// Whether two devices may use the internet to find each other. Tests stay on one computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Anywhere,
    ThisComputer,
}

pub async fn endpoint(key: SecretKey, reach: Reach) -> Result<Endpoint, String> {
    let builder = match reach {
        Reach::Anywhere => Endpoint::builder(presets::N0),
        Reach::ThisComputer => Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .map_err(|e| e.to_string())?,
    };
    builder.secret_key(key).alpns(vec![PROTOCOL.to_vec()]).bind().await.map_err(|e| e.to_string())
}

pub async fn read_question(from: &mut RecvStream) -> Result<Vec<u8>, String> {
    timeout(PATIENCE_TO_ANSWER, from.read_to_end(LONGEST_QUESTION))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

pub async fn write(to: &mut SendStream, text: &[u8]) -> Result<(), String> {
    to.write_all(text).await.map_err(|e| e.to_string())?;
    to.finish().map_err(|e| e.to_string())
}

/// What the QR code says: which computer, and a secret that works once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    pub computer: EndpointId,
    pub secret: [u8; 16],
}

impl Invite {
    const START: &str = "VIBELENS1";

    pub fn new(computer: EndpointId) -> Result<Self, String> {
        let mut secret = [0; 16];
        getrandom::fill(&mut secret).map_err(|e| e.to_string())?;
        Ok(Self { computer, secret })
    }

    /// Capital letters and digits only, which keeps the QR code small.
    pub fn text(&self) -> String {
        let bytes = [&self.computer.as_bytes()[..], &self.secret].concat();
        format!("{}{}", Self::START, data_encoding::BASE32_NOPAD.encode(&bytes))
    }

    pub fn read(text: &str) -> Option<Self> {
        let tidy: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
        let bytes = data_encoding::BASE32_NOPAD.decode(tidy.strip_prefix(Self::START)?.as_bytes()).ok()?;
        let (computer, secret) = bytes.split_first_chunk::<32>()?;
        Some(Self { computer: EndpointId::from_bytes(computer).ok()?, secret: secret.try_into().ok()? })
    }

    pub fn secret_text(&self) -> String {
        data_encoding::BASE32_NOPAD.encode(&self.secret)
    }
}

/// The phone's end: asks one computer and gets answers, connecting again when needed.
pub struct Caller {
    endpoint: Endpoint,
    computer: EndpointAddr,
    live: Mutex<Option<Connection>>,
}

impl Caller {
    pub fn new(endpoint: Endpoint, computer: EndpointAddr) -> Self {
        Self { endpoint, computer, live: Mutex::new(None) }
    }

    async fn connection(&self, fresh: bool) -> Result<Connection, String> {
        let mut live = self.live.lock().await;
        if fresh {
            *live = None;
        }
        if let Some(c) = live.as_ref().filter(|c| c.close_reason().is_none()) {
            return Ok(c.clone());
        }
        let c = timeout(PATIENCE_TO_CONNECT, self.endpoint.connect(self.computer.clone(), PROTOCOL))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        *live = Some(c.clone());
        Ok(c)
    }

    /// Asking twice is safe: the computer recognises a question it has already answered.
    pub async fn ask(&self, question: &str) -> Result<String, String> {
        let mut why = String::new();
        for fresh in [false, true] {
            let connection = self.connection(fresh).await?;
            match timeout(PATIENCE_TO_ANSWER, once(&connection, question)).await {
                Ok(Ok(answer)) => return Ok(answer),
                Ok(Err(e)) => why = e,
                Err(e) => why = e.to_string(),
            }
        }
        Err(why)
    }

    pub async fn close(&self) {
        if let Some(c) = self.live.lock().await.take() {
            c.close(0u32.into(), b"bye");
        }
    }
}

async fn once(connection: &Connection, question: &str) -> Result<String, String> {
    let (mut to, mut from) = connection.open_bi().await.map_err(|e| e.to_string())?;
    write(&mut to, question.as_bytes()).await?;
    let answer = from.read_to_end(LONGEST_ANSWER).await.map_err(|e| e.to_string())?;
    String::from_utf8(answer).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invites_survive_the_trip() {
        let invite = Invite::new(SecretKey::from_bytes(&[7; 32]).public()).unwrap();
        let text = invite.text();
        assert!(text.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()), "{text}");
        assert_eq!(Invite::read(&text), Some(invite.clone()));
        let messy = format!(" {}\n{} ", text[..30].to_lowercase(), &text[30..]);
        assert_eq!(Invite::read(&messy), Some(invite));
        for bad in ["", "VIBELENS1", "https://example.com", &text[..text.len() - 4]] {
            assert_eq!(Invite::read(bad), None, "{bad}");
        }
    }
}
