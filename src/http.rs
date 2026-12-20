//! Just enough HTTP for Den: one thread per client, one request per connection, and a limit on
//! everything a client can make us wait for or keep in memory.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MAX_HEAD: u64 = 16 * 1024;
const MAX_BODY: usize = 1024 * 1024;
const MAX_CLIENTS: usize = 200;
/// To send a whole request, then to take each part of the answer.
const PATIENCE: Duration = Duration::from_secs(20);

/// The client's side of the connection, which closes for us once the time is up.
struct Incoming {
    stream: TcpStream,
    end: Instant,
}

impl Read for Incoming {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buffer)
    }
}

pub struct Request {
    pub method: String,
    pub url: String,
    headers: Vec<(String, String)>,
    reader: BufReader<Incoming>,
}

impl Request {
    /// None: not HTTP, or the client left.
    fn read(stream: TcpStream) -> Option<Request> {
        let mut reader = BufReader::new(Incoming { stream, end: Instant::now() + PATIENCE });
        let mut head = reader.by_ref().take(MAX_HEAD);
        let mut line = || {
            let mut bytes = Vec::new();
            head.read_until(b'\n', &mut bytes).ok().filter(|_| bytes.ends_with(b"\n"))?;
            Some(String::from_utf8_lossy(&bytes).trim_end().to_string())
        };
        let first = line()?;
        let mut words = first.split(' ');
        let (method, url, version) = (words.next()?.to_string(), words.next()?.to_string(), words.next()?);
        if !version.starts_with("HTTP/1.") {
            return None;
        }
        let mut headers = Vec::new();
        loop {
            let line = line()?;
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':')?;
            headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
        }
        Some(Request { method, url, headers, reader })
    }

    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(n, _)| n == name).map_or("", |(_, value)| value)
    }

    pub fn body(&mut self) -> Result<String, String> {
        let chunked = self.header("transfer-encoding").eq_ignore_ascii_case("chunked");
        let length: usize = match self.header("content-length") {
            "" => 0,
            length => length.parse().map_err(|_| "wrong Content-Length")?,
        };
        if length > MAX_BODY {
            return Err("too large".into());
        }
        if self.header("expect").eq_ignore_ascii_case("100-continue") {
            let _ = self.reader.get_mut().stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        let bytes = if chunked { self.chunks()? } else { self.exactly(length)? };
        String::from_utf8(bytes).map_err(|_| "not valid UTF-8".into())
    }

    fn exactly(&mut self, length: usize) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        self.reader.by_ref().take(length as u64).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() == length { Ok(bytes) } else { Err("the request was cut".into()) }
    }

    fn chunks(&mut self) -> Result<Vec<u8>, String> {
        let mut all = Vec::new();
        loop {
            let mut line = String::new();
            self.reader.by_ref().take(100).read_line(&mut line).map_err(|e| e.to_string())?;
            let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "wrong chunk")?;
            if size == 0 {
                return Ok(all);
            }
            if size > MAX_BODY - all.len() {
                return Err("too large".into());
            }
            all.extend(self.exactly(size)?);
            self.exactly(2)?;
        }
    }

    /// Answers, and that is the end of the connection.
    pub fn respond(self, status: u16, headers: &[(&str, &str)], body: &[u8]) {
        let reason = match status {
            200 => "OK",
            202 => "Accepted",
            400 => "Bad Request",
            401 => "Unauthorized",
            404 => "Not Found",
            409 => "Conflict",
            405 => "Method Not Allowed",
            _ => "Error",
        };
        let mut answer = format!("HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
        for (name, value) in headers {
            answer.push_str(&format!("{name}: {value}\r\n"));
        }
        let mut answer = (answer + "\r\n").into_bytes();
        if self.method != "HEAD" {
            answer.extend_from_slice(body);
        }
        let mut stream = &self.reader.get_ref().stream;
        if stream.set_write_timeout(Some(PATIENCE)).is_err() || stream.write_all(&answer).is_err() {
            return;
        }
        // Closing while the client still sends would lose the answer: take what is on its way, a little.
        let _ = stream.shutdown(Shutdown::Write);
        let mut rest = Incoming { stream: self.reader.into_inner().stream, end: Instant::now() + Duration::from_secs(2) }.take(2 * MAX_BODY as u64);
        let _ = io::copy(&mut rest, &mut io::sink());
    }
}

/// Serves until the end of the program.
pub fn serve(listener: TcpListener, handle: impl Fn(Request) + Send + Sync + 'static) {
    let (handle, clients) = (Arc::new(handle), Arc::new(AtomicUsize::new(0)));
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            // Often "too many open files": it passes, the door must stay open.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if clients.load(Ordering::SeqCst) >= MAX_CLIENTS {
            continue;
        }
        let place = Place::take(&clients);
        let handle = handle.clone();
        let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
            let _place = place;
            if let Some(request) = Request::read(stream) {
                handle(request);
            }
        });
    }
}

/// One more client, for as long as this exists.
struct Place(Arc<AtomicUsize>);

impl Place {
    fn take(clients: &Arc<AtomicUsize>) -> Place {
        clients.fetch_add(1, Ordering::SeqCst);
        Place(clients.clone())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
