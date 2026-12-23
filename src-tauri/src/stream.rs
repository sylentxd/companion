//! Stream mode: a small card for OBS (ui/stream.html), served to programs on this PC only, while the setting is on.
//! It carries the game, its progress and the goal: nothing about whose they are.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Fixed: the link stays in the streamer's OBS.
pub const PORT: u16 = 28455;

/// What the card shows now, as JSON (core.rs: stream_view).
pub type State = Arc<Mutex<String>>;

pub struct Stream { on: Arc<AtomicBool>, at: SocketAddr, thread: Option<std::thread::JoinHandle<()>> }

impl Stream {
    /// `files`: a file of ui/ with its type (main.rs).
    pub fn start(port: u16, state: State, files: impl Fn(&str) -> Option<(Vec<u8>, String)> + Send + Sync + 'static) -> std::io::Result<Stream> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let (at, on, files) = (listener.local_addr()?, Arc::new(AtomicBool::new(true)), Arc::new(files));
        let going = on.clone();
        let thread = std::thread::spawn(move || for client in listener.incoming() {
            if !going.load(Ordering::SeqCst) { return; }
            let Ok(client) = client else { std::thread::sleep(Duration::from_millis(100)); continue };
            let (state, files) = (state.clone(), files.clone());
            // (Each on its own thread: a browser may open one it doesn't use.)
            std::thread::spawn(move || { let _ = serve(client, at.port(), &state, &*files); });
        });
        Ok(Stream { on, at, thread: Some(thread) })
    }
    pub fn link(&self) -> String { format!("http://127.0.0.1:{}/", self.at.port()) }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.on.store(false, Ordering::SeqCst);
        // (It waits for a visitor: this one lets it see that it's off.)
        if TcpStream::connect_timeout(&self.at, Duration::from_secs(1)).is_ok() {
            if let Some(thread) = self.thread.take() { let _ = thread.join(); }
        }
    }
}

fn serve(mut client: TcpStream, port: u16, state: &State, files: &dyn Fn(&str) -> Option<(Vec<u8>, String)>) -> std::io::Result<()> {
    client.set_read_timeout(Some(Duration::from_secs(2)))?;
    client.set_write_timeout(Some(Duration::from_secs(5)))?;
    let (mut asked, mut part) = (Vec::new(), [0u8; 1024]);
    while !asked.windows(4).any(|end| end == b"\r\n\r\n") {
        let n = client.read(&mut part)?;
        if n == 0 || asked.len() > 16 * 1024 { return Ok(()); }
        asked.extend(&part[..n]);
    }
    let (status, kind, body) = answer(&String::from_utf8_lossy(&asked), port, state, files).unwrap_or(("404 Not Found", "text/plain".into(), vec![]));
    client.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n", body.len()).as_bytes())?;
    client.write_all(&body)
}

fn answer(asked: &str, port: u16, state: &State, files: &dyn Fn(&str) -> Option<(Vec<u8>, String)>) -> Option<(&'static str, String, Vec<u8>)> {
    let mut lines = asked.lines();
    let path = lines.next()?.strip_prefix("GET ")?.split([' ', '?']).next()?;
    let host = lines.find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("host")).map(|(_, host)| host.trim()))?;
    // Only under this PC's own name: a website that points its name here (to read this) gets nothing.
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") { return None; }
    if path == "/state" { return Some(("200 OK", "application/json".into(), state.lock().ok()?.clone().into_bytes())); }
    let file = if path == "/" { "stream.html" } else { path.strip_prefix('/').filter(|file| file.starts_with("fonts/") && !file.contains(".."))? };
    let (body, kind) = files(file)?;
    Some(("200 OK", kind, body))
}
