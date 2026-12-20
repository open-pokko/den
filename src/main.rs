//! Pokko Den: one small program that keeps your Poks' memory as Markdown files.

mod mcp;
mod vault;

use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tiny_http::{Header, Method, Request, Response, Server};
use vault::Vault;

const PAGE: &str = include_str!("ui.html");
const FONT: &[u8] = include_bytes!("geist.woff2");
const MAX_BODY: u64 = 1024 * 1024;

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

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("valid header")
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
    let mut text = String::new();
    request.as_reader().take(MAX_BODY + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
    if text.len() as u64 > MAX_BODY {
        return Err("too large".into());
    }
    serde_json::from_str(&text).map_err(|_| "not valid JSON".into())
}

/// The web page's API.
fn api(vault: &Vault, method: &Method, sent: &Value, path: &str, url: &str) -> Result<Value, (u16, String)> {
    let bad = |e: String| (400, e);
    Ok(match (method, path) {
        (Method::Get, "/api/graph") => {
            let notes = vault.all();
            let edges: Vec<Value> = notes
                .values()
                .flat_map(|n| vault::links(&n.text).into_iter().filter_map(|l| vault::resolve(&l, notes.keys()).filter(|t| **t != n.name).map(|t| json!([n.name, t]))).collect::<Vec<_>>())
                .collect();
            json!({ "notes": notes.keys().collect::<Vec<_>>(), "links": edges })
        }
        (Method::Get, "/api/search") => json!(vault.search(&query(url, "q"), 50).iter().map(|h| json!({ "name": h.name, "excerpt": h.excerpt })).collect::<Vec<_>>()),
        (Method::Get, "/api/note") => {
            let (note, backlinks) = vault.read(&query(url, "name")).map_err(|e| (404, e))?;
            json!({ "name": note.name, "text": note.text, "linkedFrom": backlinks })
        }
        (Method::Put, "/api/note") => {
            let name = query(url, "name");
            json!({ "name": vault.write(&name, sent["text"].as_str().ok_or_else(|| bad("missing text".into()))?).map_err(bad)? })
        }
        (Method::Delete, "/api/note") => {
            vault.delete(&query(url, "name")).map_err(|e| (404, e))?;
            json!({ "ok": true })
        }
        _ => return Err((404, "not found".into())),
    })
}

fn serve(den: &Den, mut request: Request) {
    let url = request.url().to_string();
    let path = url.split('?').next().unwrap_or("/").to_string();
    let reply = |request: Request, status: u16, value: Value| {
        let _ = request.respond(Response::from_string(value.to_string()).with_status_code(status).with_header(header("Content-Type", "application/json")));
    };

    if path == "/" && *request.method() == Method::Get {
        let page = Response::from_string(PAGE)
            .with_header(header("Content-Type", "text/html; charset=utf-8"))
            // The page only ever talks to this server, whatever a note contains.
            .with_header(header("Content-Security-Policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; font-src 'self'; connect-src 'self'; frame-ancestors 'none'"))
            .with_header(header("Referrer-Policy", "no-referrer"));
        let _ = request.respond(page);
        return;
    }
    if path == "/geist.woff2" && *request.method() == Method::Get {
        let font = Response::from_data(FONT).with_header(header("Content-Type", "font/woff2")).with_header(header("Cache-Control", "max-age=31536000"));
        let _ = request.respond(font);
        return;
    }
    if path == "/health" {
        return reply(request, 200, json!({ "ok": true }));
    }
    let given = request.headers().iter().find(|h| h.field.equiv("Authorization")).and_then(|h| h.value.as_str().strip_prefix("Bearer ")).unwrap_or("");
    if !same(given, &den.token) {
        return reply(request, 401, json!({ "error": "wrong or missing token" }));
    }

    if path == "/mcp" {
        if *request.method() != Method::Post {
            return reply(request, 405, json!({ "error": "use POST" }));
        }
        let message = match body(&mut request) {
            Ok(message) => message,
            Err(e) => return reply(request, 400, json!({ "error": e })),
        };
        let answer = mcp::handle(&den.vault.lock().unwrap_or_else(|p| p.into_inner()), &message);
        return match answer {
            Some(answer) => reply(request, 200, answer),
            None => {
                let _ = request.respond(Response::empty(202));
            }
        };
    }
    // The whole request first, then the notes: a slow client keeps nobody waiting.
    let method = request.method().clone();
    let sent = match if method == Method::Put { body(&mut request) } else { Ok(Value::Null) } {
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
    let den = Arc::new(Den { token: token(&dir)?, vault: Mutex::new(vault) });
    let server = Arc::new(Server::http(&listen).map_err(|e| format!("cannot listen on {listen}: {e}"))?);
    println!("Pokko Den is listening on http://{listen}");
    println!("Notes: {}", dir.display());
    if std::env::var("DEN_TOKEN").is_err() {
        println!("Token: in {}", dir.join(".token").display());
    }
    // A few threads are plenty at home, and a slow client does not block the others.
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let (server, den) = (server.clone(), den.clone());
            std::thread::spawn(move || {
                for request in server.incoming_requests() {
                    serve(&den, request);
                }
            })
        })
        .collect();
    for worker in workers {
        let _ = worker.join();
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("pokko-den: {error}");
        std::process::exit(1);
    }
}
