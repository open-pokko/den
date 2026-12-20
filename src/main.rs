//! Pokko Den: one small program that keeps your Poks' memory as Markdown files.

mod http;
mod mcp;
mod vault;

use http::Request;
use serde_json::{json, Value};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use vault::Vault;

const PAGE: &str = include_str!("ui.html");
const FONT: &[u8] = include_bytes!("geist.woff2");

struct Den {
    // One change at a time, so two Poks cannot overwrite each other.
    vault: Mutex<Vault>,
    token: String,
}

/// The password: given with DEN_TOKEN, or made once and kept next to the notes.
fn token(dir: &Path) -> Result<String, String> {
    if let Ok(token) = std::env::var("DEN_TOKEN") {
        return if token.len() >= 16 { Ok(token) } else { Err("DEN_TOKEN must be at least 16 characters".into()) };
    }
    let file = dir.join(".token");
    if let Ok(saved) = std::fs::read_to_string(&file) {
        if saved.trim().len() >= 16 {
            return Ok(saved.trim().to_string());
        }
    }
    let mut bytes = [0u8; 24];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| e.to_string())?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&file)
        .and_then(|mut f| std::io::Write::write_all(&mut f, token.as_bytes()))
        .map_err(|e| e.to_string())?;
    Ok(token)
}

/// Compares without telling how many characters were right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |diff, (x, y)| diff | (x ^ y)) == 0
}

fn query(url: &str, key: &str) -> String {
    let raw = url.split_once('?').map_or("", |(_, q)| q);
    let value = raw.split('&').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key)).map_or("", |(_, v)| v);
    let mut bytes = Vec::new();
    let mut rest = value.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let hex = (first == b'%' && tail.len() >= 2).then(|| std::str::from_utf8(&tail[..2]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        match hex {
            Some(byte) => {
                bytes.push(byte);
                rest = &tail[2..];
            }
            None => {
                bytes.push(if first == b'+' { b' ' } else { first });
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn body(request: &mut Request) -> Result<Value, String> {
    serde_json::from_str(&request.body()?).map_err(|_| "not valid JSON".into())
}

/// The web page's API.
fn api(vault: &Vault, method: &str, sent: &Value, path: &str, url: &str) -> Result<Value, (u16, String)> {
    let bad = |e: String| (400, e);
    Ok(match (method, path) {
        ("GET", "/api/graph") => {
            let notes = vault.all();
            let names = vault::Names::new(&notes);
            let edges: Vec<Value> = notes
                .values()
                .flat_map(|n| vault::links(&n.text).into_iter().filter_map(|l| names.find(&l).filter(|t| **t != n.name).map(|t| json!([n.name, t]))).collect::<Vec<_>>())
                .collect();
            json!({ "notes": notes.keys().collect::<Vec<_>>(), "links": edges })
        }
        ("GET", "/api/search") => json!(vault.search(&query(url, "q"), 50).iter().map(|h| json!({ "name": h.name, "excerpt": h.excerpt })).collect::<Vec<_>>()),
        ("GET", "/api/note") => {
            let (note, backlinks) = vault.read(&query(url, "name")).map_err(|e| (404, e))?;
            json!({ "name": note.name, "text": note.text, "linkedFrom": backlinks })
        }
        ("PUT", "/api/note") => {
            let name = query(url, "name");
            // "was": the text the page started from. A Pok may have added a line since: saving would erase it.
            if sent["was"].as_str().is_some_and(|was| vault.read(&name).is_ok_and(|(note, _)| note.text != was)) {
                return Err((409, "the note has changed since it was opened".into()));
            }
            json!({ "name": vault.write(&name, sent["text"].as_str().ok_or_else(|| bad("missing text".into()))?).map_err(bad)? })
        }
        ("DELETE", "/api/note") => {
            vault.delete(&query(url, "name")).map_err(|e| (404, e))?;
            json!({ "ok": true })
        }
        _ => return Err((404, "not found".into())),
    })
}

fn serve(den: &Den, mut request: Request) {
    let url = request.url.clone();
    let path = url.split('?').next().unwrap_or("/").to_string();
    let reply = |request: Request, status: u16, value: Value| request.respond(status, &[("Content-Type", "application/json")], value.to_string().as_bytes());

    if path == "/" && request.method == "GET" {
        let headers = [
            ("Content-Type", "text/html; charset=utf-8"),
            // The page only ever talks to this server, whatever a note contains.
            ("Content-Security-Policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; font-src 'self'; connect-src 'self'; frame-ancestors 'none'"),
            ("Referrer-Policy", "no-referrer"),
        ];
        return request.respond(200, &headers, PAGE.as_bytes());
    }
    if path == "/geist.woff2" && request.method == "GET" {
        return request.respond(200, &[("Content-Type", "font/woff2"), ("Cache-Control", "max-age=31536000")], FONT);
    }
    if path == "/health" {
        return reply(request, 200, json!({ "ok": true }));
    }
    let given = request.header("authorization").strip_prefix("Bearer ").unwrap_or("");
    if !same(given, &den.token) {
        return reply(request, 401, json!({ "error": "wrong or missing token" }));
    }

    if path == "/mcp" {
        if request.method != "POST" {
            return reply(request, 405, json!({ "error": "use POST" }));
        }
        let message = match body(&mut request) {
            Ok(message) => message,
            Err(e) => return reply(request, 400, json!({ "error": e })),
        };
        let answer = mcp::handle(&den.vault.lock().unwrap_or_else(|p| p.into_inner()), &message);
        return match answer {
            Some(answer) => reply(request, 200, answer),
            None => request.respond(202, &[], b""),
        };
    }
    // The whole request first, then the notes: a slow client keeps nobody waiting.
    let method = request.method.clone();
    let sent = match if method == "PUT" { body(&mut request) } else { Ok(Value::Null) } {
        Ok(sent) => sent,
        Err(e) => return reply(request, 400, json!({ "error": e })),
    };
    let result = api(&den.vault.lock().unwrap_or_else(|p| p.into_inner()), &method, &sent, &path, &url);
    match result {
        Ok(value) => reply(request, 200, value),
        Err((status, error)) => reply(request, status, json!({ "error": error })),
    }
}

fn run() -> Result<(), String> {
    let dir = PathBuf::from(std::env::var("DEN_DIR").unwrap_or_else(|_| "notes".into()));
    let listen = std::env::var("DEN_LISTEN").unwrap_or_else(|_| "127.0.0.1:7777".into());
    let vault = Vault::open(&dir)?;
    let den = Den { token: token(&dir)?, vault: Mutex::new(vault) };
    let listener = TcpListener::bind(&listen).map_err(|e| format!("cannot listen on {listen}: {e}"))?;
    println!("Pokko Den is listening on http://{listen}");
    println!("Notes: {}", dir.display());
    if std::env::var("DEN_TOKEN").is_err() {
        println!("Token: in {}", dir.join(".token").display());
    }
    http::serve(listener, move |request| serve(&den, request));
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("pokko-den: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_written_on_the_map_is_translated() {
        assert!(!super::PAGE.contains("fillText(\""), "a text drawn as it is stays in French for everyone");
    }
}
