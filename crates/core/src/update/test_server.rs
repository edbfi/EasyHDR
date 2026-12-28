//! A web server for tests, which answers every request on a connection of its own.

#![expect(clippy::unwrap_used)]

use super::digest::Fingerprint;
use parking_lot::Mutex;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

#[derive(Clone)]
pub struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    sent: usize,
}

impl Reply {
    pub fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
            sent: usize::MAX,
        }
    }

    pub fn ok(body: impl AsRef<[u8]>) -> Self {
        Self::status(200).body(body)
    }

    pub fn body(mut self, body: impl AsRef<[u8]>) -> Self {
        self.body = body.as_ref().to_vec();
        self
    }

    pub fn with(mut self, header: &'static str, value: &str) -> Self {
        self.headers.push((header, value.to_string()));
        self
    }

    /// Close the connection after so many bytes of the body.
    pub fn cut_after(mut self, bytes: usize) -> Self {
        self.sent = bytes;
        self
    }

    fn send(&self, stream: &mut TcpStream) {
        let mut head = format!(
            "HTTP/1.1 {} Test\r\ncontent-length: {}\r\nconnection: close\r\n",
            self.status,
            self.body.len()
        );
        for (name, value) in &self.headers {
            head.extend([name, ": ", value, "\r\n"]);
        }
        head += "\r\n";
        // The client may be gone
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&self.body[..self.sent.min(self.body.len())]);
    }
}

pub struct TestServer {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
}

impl TestServer {
    /// `answer` receives the head of the request, with the header names in lowercase.
    pub fn start(answer: impl Fn(&str) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let request = read_head(&mut stream);
                let reply = answer(&request);
                log.lock().push(request);
                reply.send(&mut stream);
            }
        });
        Self { address, requests }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().clone()
    }
}

fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) > 0 {
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

pub fn fingerprint(content: &[u8]) -> Fingerprint {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("content");
    std::fs::write(&path, content).unwrap();
    Fingerprint::of(&path).unwrap()
}

/// A release in the form of GitHub's API, with `content` as its executable
pub fn release_json(tag: &str, url: &str, content: &[u8]) -> String {
    let Fingerprint { size, sha256 } = fingerprint(content);
    format!(
        r#"{{"tag_name": "{tag}", "prerelease": false, "assets": [{{
            "name": "easyhdr.exe", "state": "uploaded", "size": {size}, "digest": "{sha256}",
            "browser_download_url": "{url}"}}]}}"#
    )
}
