//! The real program, used badly: slow clients, strange requests, nobody must be able to stop it.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const TOKEN: &str = "a-token-for-the-tests";

struct Den {
    child: Child,
    address: String,
    dir: std::path::PathBuf,
}

impl Drop for Den {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn den(name: &str) -> Den {
    let dir = std::env::temp_dir().join(format!("den-server-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    // A free port: taken for a moment, then given back.
    let address = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
    let child = Command::new(env!("CARGO_BIN_EXE_pokko-den"))
        .env("DEN_DIR", &dir)
        .env("DEN_LISTEN", &address)
        .env("DEN_TOKEN", TOKEN)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..200 {
        if TcpStream::connect(&address).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Den { child, address, dir }
}

impl Den {
    fn open(&self, request: &str) -> TcpStream {
        let mut stream = TcpStream::connect(&self.address).expect("Den answers the door");
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        stream
    }

    /// Status and body. 0 when there is no answer in time.
    fn ask(&self, method: &str, path: &str, body: &str) -> (u16, String) {
        let request = format!("{method} {path} HTTP/1.1\r\nHost: den\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        answer(self.open(&request))
    }
}

fn answer(mut stream: TcpStream) -> (u16, String) {
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let text = String::from_utf8_lossy(&all).into_owned();
    let status = text.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    (status, text.split_once("\r\n\r\n").map_or(String::new(), |(_, b)| b.to_string()))
}

#[test]
fn a_slow_save_does_not_block_the_others() {
    let den = den("slow-save");
    let _slow = den.open(&format!("PUT /api/note?name=A HTTP/1.1\r\nHost: den\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 5000\r\n\r\n{{"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(den.ask("GET", "/api/search?q=hello", "").0, 200);
}
