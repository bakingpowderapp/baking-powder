use super::{FETCH, Held, ROUTE, Reply, UPLOAD, hold, rpc};
use crate::browser::{self, Kind};
use sdk::json::Json;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

const READ_PATIENCE: Duration = Duration::from_secs(5);
const REQUEST_PATIENCE: Duration = Duration::from_secs(30);
const TRANSFER_PATIENCE: Duration = Duration::from_secs(120);
const DRAIN_PATIENCE: Duration = Duration::from_secs(1);
const MOST_BODY: usize = 32 << 20;
const MOST_DRAINED: u64 = 4 << 20;
const MOST_HEADERS: usize = 64;
const MOST_LINE: usize = 8 << 10;
const JSON: &str = "application/json";
const CONTINUE: &[u8] = b"HTTP/1.1 100 Continue\r\n\r\n";
const LOOPBACK: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

struct Timed<'a> {
    stream: &'a TcpStream,
    until: Instant,
}

impl<'a> Timed<'a> {
    fn within(stream: &'a TcpStream, patience: Duration) -> Timed<'a> {
        Timed { stream, until: Instant::now() + patience }
    }

    fn allow(&mut self, patience: Duration) {
        self.until = Instant::now() + patience;
    }

    fn left(&self) -> std::io::Result<Duration> {
        let left = self.until.saturating_duration_since(Instant::now()).min(READ_PATIENCE);
        if left.is_zero() { Err(ErrorKind::TimedOut.into()) } else { Ok(left) }
    }
}

impl Read for Timed<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.stream.set_read_timeout(Some(self.left()?))?;
        self.stream.read(buffer)
    }
}

impl Write for Timed<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.stream.set_write_timeout(Some(self.left()?))?;
        self.stream.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

#[derive(Default)]
struct Head {
    method: String,
    target: String,
    length: Option<usize>,
    chunked: bool,
    expects: bool,
    json: bool,
    foreign: bool,
    browsed: bool,
    hosted: Option<bool>,
}

struct Request<'a, 'b> {
    head: Head,
    reader: &'b mut BufReader<Timed<'a>>,
    read: bool,
}

impl Request<'_, '_> {
    fn body(&mut self, length: usize, patience: Option<Duration>) -> Result<Vec<u8>, Response> {
        let early = || Response::plain(400, "Bad Request", "The body ended early");
        let mut body = Vec::new();
        if body.try_reserve_exact(length).is_err() {
            return Err(Response::plain(507, "Insufficient Storage", "The app has no memory left to hold the body"));
        }
        self.read = true;
        if let Some(patience) = patience {
            self.reader.get_mut().allow(patience);
        }
        if self.head.expects && length > 0 {
            self.reader.get_mut().write_all(CONTINUE).map_err(|_| early())?;
        }
        match self.reader.by_ref().take(length as u64).read_to_end(&mut body) {
            Ok(read) if read == length => Ok(body),
            _ => Err(early()),
        }
    }

    fn unread(&self) -> bool {
        !self.read && (self.head.chunked || self.head.length.is_some_and(|length| length > 0))
    }
}

enum Body {
    Text(String),
    File(Arc<Vec<u8>>),
}

struct Response {
    status: u16,
    reason: &'static str,
    kind: &'static str,
    allow: &'static str,
    body: Body,
}

impl Response {
    fn json(json: Json) -> Response {
        Response { status: 200, reason: "OK", kind: JSON, allow: "", body: Body::Text(json.write()) }
    }

    fn empty(status: u16, reason: &'static str) -> Response {
        Response::plain(status, reason, "")
    }

    fn plain(status: u16, reason: &'static str, body: &str) -> Response {
        Response { status, reason, kind: "text/plain", allow: "", body: Body::Text(String::from(body)) }
    }
}

pub(super) fn answer(stream: TcpStream, asking: bool, held: &Held, forward: &dyn Fn(&str, &Json) -> Reply) {
    let mut reader = BufReader::new(Timed::within(&stream, REQUEST_PATIENCE));
    let (response, unread) = match read_head(&mut reader) {
        Ok(head) => {
            let mut request = Request { head, reader: &mut reader, read: false };
            let response = route(&mut request, asking, held, forward).unwrap_or_else(|refusal| refusal);
            (response, request.unread())
        }
        Err(response) => (response, false),
    };
    let patience = if matches!(response.body, Body::File(_)) { TRANSFER_PATIENCE } else { REQUEST_PATIENCE };
    if write_response(&mut Timed::within(&stream, patience), &response).is_ok() && unread {
        drain(&stream, &mut reader);
    }
}

fn drain(stream: &TcpStream, reader: &mut BufReader<Timed>) {
    let _ = stream.shutdown(Shutdown::Write);
    reader.get_mut().allow(DRAIN_PATIENCE);
    let _ = std::io::copy(&mut reader.by_ref().take(MOST_DRAINED), &mut std::io::sink());
}

fn route(request: &mut Request, asking: bool, held: &Held, forward: &dyn Fn(&str, &Json) -> Reply) -> Result<Response, Response> {
    let path = String::from(request.head.target.split('?').next().unwrap_or_default());
    if path == ROUTE {
        return called(request, asking, forward);
    }
    if path == UPLOAD {
        return uploaded(request, held);
    }
    match path.strip_prefix(FETCH).and_then(|rest| rest.strip_prefix('/')) {
        Some(rest) => fetched(&request.head, rest, held),
        None => Err(Response::plain(404, "Not Found", "Baking Powder answers MCP at /mcp, takes a file's bytes at /upload and gives a held file at /fetch")),
    }
}

fn called(request: &mut Request, asking: bool, forward: &dyn Fn(&str, &Json) -> Reply) -> Result<Response, Response> {
    if request.head.foreign {
        return Err(Response::plain(403, "Forbidden", "Baking Powder takes MCP requests from programs on this machine, not from web pages"));
    }
    hosted(&request.head)?;
    if request.head.method == "POST" && !request.head.json {
        return Err(Response::plain(415, "Unsupported Media Type", "Baking Powder takes MCP requests as application/json"));
    }
    let length = match (request.head.length, request.head.chunked) {
        (Some(length), false) => length,
        _ if request.head.method == "POST" => return Err(Response::plain(411, "Length Required", "An MCP request needs Content-Length, its JSON sent whole; a chunked body or one without a length is not taken")),
        _ => 0,
    };
    if length > MOST_BODY {
        return Err(Response::plain(413, "Content Too Large", "The body is over 32 MB"));
    }
    let body = String::from_utf8(request.body(length, None)?).map_err(|_| Response::plain(400, "Bad Request", "The body is not UTF-8"))?;
    Ok(match request.head.method.as_str() {
        "POST" => match rpc::respond(&body, asking, forward) {
            Some(json) => Response::json(json),
            None => Response::empty(202, "Accepted"),
        },
        "DELETE" => Response::empty(200, "OK"),
        _ => Response { allow: "POST, DELETE", ..Response::plain(405, "Method Not Allowed", "Baking Powder takes MCP requests by POST and keeps no stream open") },
    })
}

fn guarded(head: &Head) -> Result<(), Response> {
    if head.browsed {
        return Err(Response::plain(403, "Forbidden", "Baking Powder takes uploads and gives held files to programs on this machine, never to a web page: a request carrying Origin or Sec-Fetch-Site is refused"));
    }
    hosted(head)
}

fn hosted(head: &Head) -> Result<(), Response> {
    if head.hosted != Some(true) {
        return Err(Response::plain(403, "Forbidden", "Baking Powder answers a request only when its Host header names 127.0.0.1, localhost or [::1], and this one's does not"));
    }
    Ok(())
}

fn uploaded(request: &mut Request, held: &Held) -> Result<Response, Response> {
    let head = &request.head;
    guarded(head)?;
    if !matches!(head.method.as_str(), "POST" | "PUT") {
        return Err(Response { allow: "POST, PUT", ..Response::plain(405, "Method Not Allowed", "Baking Powder takes a file's bytes by POST, as curl --data-binary @vocals.wav with /upload?name=vocals.wav, or by PUT") });
    }
    let name = asked(&head.target, "name").and_then(|name| hold::named(&name)).ok_or_else(|| Response::plain(400, "Bad Request", "An upload carries the file's name, percent-encoded and not hidden, as /upload?name=vocals.wav; folders before the name are dropped"))?;
    if browser::kind(&name, false) != Some(Kind::Wave) {
        return Err(Response::plain(415, "Unsupported Media Type", &format!("{name} is not a .wav file, the one kind import takes")));
    }
    let length = match head.length {
        Some(length) if !head.chunked => length,
        _ => return Err(Response::plain(411, "Length Required", "An upload needs Content-Length, as curl --data-binary @vocals.wav sends")),
    };
    if length == 0 {
        return Err(Response::plain(400, "Bad Request", "The upload is empty"));
    }
    if length > hold::MOST_UPLOAD_BYTES {
        return Err(Response::plain(413, "Content Too Large", "The file is over 1 GB, the most one upload holds"));
    }
    let bytes = request.body(length, Some(TRANSFER_PATIENCE))?;
    Ok(Response::json(held.upload(name, bytes)))
}

fn fetched(head: &Head, rest: &str, held: &Held) -> Result<Response, Response> {
    guarded(head)?;
    if head.method != "GET" {
        return Err(Response { allow: "GET", ..Response::plain(405, "Method Not Allowed", "Baking Powder gives a held file by GET, as curl -o loop.wav with the URL an export's, listen's or save's reply gave") });
    }
    let id = rest.split('/').next().unwrap_or_default();
    let (name, bytes) = held.fetch(id).map_err(|gone| Response::plain(404, "Not Found", &gone))?;
    let kind = match browser::kind(&name, false) {
        Some(Kind::Wave) => "audio/wav",
        Some(Kind::Midi) => "audio/midi",
        Some(Kind::Document) => JSON,
        _ => "application/octet-stream",
    };
    Ok(Response { status: 200, reason: "OK", kind, allow: "", body: Body::File(bytes) })
}

fn asked(target: &str, key: &str) -> Option<String> {
    let (_, query) = target.split_once('?')?;
    query.split('&').filter_map(|pair| pair.split_once('=')).find(|(name, _)| *name == key).and_then(|(_, value)| decoded(value))
}

fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'+' => b' ',
            b'%' => {
                let high = char::from(rest.next()?).to_digit(16)?;
                let low = char::from(rest.next()?).to_digit(16)?;
                (high * 16 + low) as u8
            }
            plain => plain,
        });
    }
    String::from_utf8(bytes).ok()
}

fn read_line(reader: &mut impl BufRead, line: &mut String) -> Result<bool, Response> {
    line.clear();
    let read = reader.by_ref().take(MOST_LINE as u64).read_line(line);
    if line.len() >= MOST_LINE && !line.ends_with('\n') {
        return Err(Response::plain(431, "Request Header Fields Too Large", "A header line is over 8 KB"));
    }
    Ok(read.is_ok())
}

fn read_head(reader: &mut impl BufRead) -> Result<Head, Response> {
    let mut line = String::new();
    if !read_line(reader, &mut line)? || line.trim().is_empty() {
        return Err(Response::plain(400, "Bad Request", "No request line"));
    }
    let mut words = line.split_whitespace();
    let (Some(method), Some(target)) = (words.next(), words.next()) else {
        return Err(Response::plain(400, "Bad Request", "The request line needs a method and a target"));
    };
    let mut head = Head { method: String::from(method), target: String::from(target), ..Head::default() };
    let mut ended = false;
    for _ in 0..MOST_HEADERS {
        if !read_line(reader, &mut line)? {
            return Err(Response::plain(400, "Bad Request", "The headers would not read"));
        }
        let header = line.trim_end();
        if header.is_empty() {
            ended = true;
            break;
        }
        let Some((name, value)) = header.split_once(':').map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim())) else {
            continue;
        };
        match name.as_str() {
            "content-length" => head.length = Some(value.parse().map_err(|_| Response::plain(400, "Bad Request", "Content-Length is not a number"))?),
            "transfer-encoding" => head.chunked = true,
            "expect" => head.expects |= value.eq_ignore_ascii_case("100-continue"),
            "content-type" => head.json |= value.split(';').next().is_some_and(|kind| kind.trim().eq_ignore_ascii_case(JSON)),
            "host" => head.hosted = Some(head.hosted.unwrap_or(true) && loopback(&value.to_ascii_lowercase())),
            "origin" => {
                head.browsed = true;
                head.foreign |= !local(value);
            }
            "sec-fetch-site" => head.browsed = true,
            _ => {}
        }
    }
    if !ended {
        return Err(Response::plain(431, "Request Header Fields Too Large", "The request holds over 64 headers"));
    }
    Ok(head)
}

fn local(origin: &str) -> bool {
    let host = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")).unwrap_or_default();
    loopback(host)
}

fn loopback(host: &str) -> bool {
    LOOPBACK.iter().filter_map(|name| host.strip_prefix(name)).any(|rest| rest.is_empty() || rest.starts_with(':'))
}

fn write_response(stream: &mut impl Write, response: &Response) -> std::io::Result<()> {
    let (body, guard) = match &response.body {
        Body::Text(text) => (text.as_bytes(), ""),
        Body::File(bytes) => (bytes.as_slice(), "Cross-Origin-Resource-Policy: same-origin\r\n"),
    };
    let allow = if response.allow.is_empty() { String::new() } else { format!("Allow: {}\r\n", response.allow) };
    let head = format!("HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{allow}{guard}Connection: close\r\n\r\n", response.status, response.reason, response.kind, body.len());
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}
