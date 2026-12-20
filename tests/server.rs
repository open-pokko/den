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

#[test]
fn saving_the_page_keeps_what_a_pok_added_meanwhile() {
    let den = den("conflict");
    let add = |text: &str| den.ask("POST", "/mcp", &format!("{{\"id\":1,\"method\":\"tools/call\",\"params\":{{\"name\":\"remember\",\"arguments\":{{\"name\":\"Sam\",\"text\":\"{text}\"}}}}}}"));
    add("one");
    add("two"); // after the page was opened on "one"
    assert_eq!(den.ask("PUT", "/api/note?name=Sam", r#"{"text":"one, corrected\n","was":"one\n"}"#).0, 409);
    assert!(den.ask("GET", "/api/note?name=Sam", "").1.contains("two"));
    assert_eq!(den.ask("PUT", "/api/note?name=Sam", r#"{"text":"all corrected\n","was":"one\ntwo\n"}"#).0, 200);
    assert_eq!(den.ask("PUT", "/api/note?name=New", r#"{"text":"hello","was":""}"#).0, 200);
}

/// What a client without the password can do: nothing that others would notice.
#[test]
fn strangers_cannot_stop_it() {
    let mut den = den("strangers");
    for length in ["10000000000000", "4611686018427387904", "18446744073709551615"] {
        let (status, _) = answer(den.open(&format!("POST /mcp HTTP/1.1\r\nHost: den\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")));
        assert_eq!(status, 401, "{length}");
    }
    let _slow: Vec<TcpStream> = (0..20).map(|_| den.open("POST /mcp HTTP/1.1\r\nHost: den\r\nContent-Length: 5000\r\n\r\n{")).collect();
    let _silent: Vec<TcpStream> = (0..20).map(|_| den.open("")).collect();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(den.ask("GET", "/health", "").0, 200);
    assert!(den.child.try_wait().unwrap().is_none(), "still the same program");
}

#[test]
fn every_way_to_send_a_request_works() {
    let den = den("requests");
    let save = format!("PUT /api/note?name=%C3%89t%C3%A9 HTTP/1.1\r\nhost: den\r\nauthorization: Bearer {TOKEN}\r\n");
    let (first, second) = ("{\"text\":\"caf", "é au lait\"}");
    let chunked = format!("{save}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:X}; note\r\n{second}\r\n0\r\n\r\n", first.len(), second.len());
    assert_eq!(answer(den.open(&chunked)).0, 200);
    let (status, note) = den.ask("GET", "/api/note?name=%C3%A9t%C3%A9", "");
    assert!(status == 200 && note.contains("café au lait"), "{status} {note}");
    // curl asks before sending a long body.
    let waits = den.open(&format!("{save}Expect: 100-continue\r\nContent-Length: 13\r\n\r\n"));
    std::thread::sleep(Duration::from_millis(100));
    (&waits).write_all(b"{\"text\":\"ok\"}").unwrap();
    let mut all = String::new();
    (&waits).read_to_string(&mut all).unwrap();
    assert!(all.starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK"), "{all}");
    // Too long: refused, and the client gets to read why.
    let (status, why) = den.ask("PUT", "/api/note?name=A", &format!("{{\"text\":\"{}\"}}", "x".repeat(1_500_000)));
    assert!(status == 400 && why.contains("too large"), "{status} {why}");
    assert_eq!(answer(den.open("HEAD /health HTTP/1.1\r\n\r\n")), (200, String::new()));
}
