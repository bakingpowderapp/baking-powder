use sdk::json::Json;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

mod aim;
mod arrange;
mod bands;
mod catalogue;
mod duck;
mod harmony;
mod headroom;
mod hold;
mod http;
mod identity;
mod library;
mod notes;
mod path;
mod picks;
mod presets;
mod rpc;
mod skim;
mod tools;
mod write;

pub(crate) use aim::sampled;
pub(crate) use arrange::{counted, song_end};
pub use bands::unheard;
pub use duck::{duck_refusal, duck_story};
pub use headroom::{Level, lowered, next_lowering, staged, staging};
pub use hold::{Fetch, Held};
pub use library::Shelf;
pub use tools::{Bounces, Host, Lineup, Listening, Mixdown, Sink, WaveRead, browsing, housed, listening, serve};
pub use write::Revisions;
pub(crate) use write::listed;

pub const DEFAULT_PORT: u16 = 9393;
pub const LEAST_PORT: u16 = 1024;
pub const ROUTE: &str = "/mcp";
pub const UPLOAD: &str = "/upload";
pub const FETCH: &str = "/fetch";
pub const LISTEN: &str = "listen";
pub const LIBRARY: &str = "library";
pub const EXPORT: &str = "export";
pub const SWELL: &str = "swell";
pub const PURGE: &str = "purge";
pub const BOUNCE: &str = "bounce";
pub const FLATTEN_TOOL: &str = "flatten";
pub const DUCK: &str = "duck";
pub const HEADROOM: &str = "headroom";
const PATIENCE: Duration = Duration::from_secs(10);
const WALK_PATIENCE: Duration = Duration::from_secs(120);
const RENDER_PATIENCE: Duration = Duration::from_secs(600);
const LAND_PATIENCE: Duration = Duration::from_secs(600);
const CLAIM_PATIENCE: Duration = Duration::from_millis(50);
const POKE: Duration = Duration::from_secs(1);
const MOST_REPLY_BYTES: usize = 40_000;
const CLOSED: &str = "Baking Powder has closed its server";
const LATE: &str = "Baking Powder did not answer in time: an edit waits while the user drags or an export renders in the app, and the calls behind it wait too, so try again";
const WAITING: u8 = 0;
const CLAIMED: u8 = 1;
const ABANDONED: u8 = 2;
const WALKING: u8 = 3;
const WALKED: u8 = 4;
const LANDING: u8 = 5;

pub fn edits(tool: &str) -> bool {
    catalogue::edits(tool)
}

pub fn base(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

pub fn address(port: u16) -> String {
    format!("{}{ROUTE}", base(port))
}

pub fn setup(port: u16, asking: bool) -> String {
    let address = address(port);
    let ask = if asking { format!(" {}", catalogue::ASK) } else { String::new() };
    format!("Baking Powder MCP: streamable HTTP at {address}; local only, JSON-RPC POST, no token. The app serves it while the user has it open: if it does not connect, say so and stop. Never open, launch, quit or automate Baking Powder. Reconnect after setup changes. Call read first; manual provides help.{ask}\n\nJSON config: {{\"mcpServers\": {{\"baking-powder\": {{\"type\": \"http\", \"url\": \"{address}\"}}}}}}\n\nTOML config:\n[mcp_servers.baking-powder]\nurl = \"{address}\"\n")
}

#[derive(Default)]
pub struct Status {
    client: Option<String>,
    calls: u64,
    last: Option<(String, Instant)>,
}

impl Status {
    pub fn connected(&mut self, client: String) {
        *self = Status { client: Some(client), ..Status::default() };
    }

    pub fn called(&mut self, tool: &str) {
        self.calls += 1;
        self.last = Some((String::from(tool), Instant::now()));
    }

    pub fn client(&self) -> Option<&str> {
        self.client.as_deref()
    }

    pub fn calls(&self) -> u64 {
        self.calls
    }

    pub fn last(&self) -> Option<(&str, Duration)> {
        self.last.as_ref().map(|(tool, at)| (tool.as_str(), at.elapsed()))
    }
}

#[derive(Default)]
pub struct Pulse {
    ticks: AtomicU64,
    prompt: Mutex<Option<&'static str>>,
}

impl Pulse {
    pub fn tick(&self) {
        self.ticks.fetch_add(1, Ordering::Relaxed);
    }

    pub fn show(&self, prompt: Option<&'static str>) {
        *self.prompt.lock().unwrap_or_else(PoisonError::into_inner) = prompt;
    }

    fn ticks(&self) -> u64 {
        self.ticks.load(Ordering::Relaxed)
    }

    fn late(&self, blocked: bool) -> String {
        let prompt = *self.prompt.lock().unwrap_or_else(PoisonError::into_inner);
        match prompt.filter(|_| blocked) {
            Some(prompt) => format!("Baking Powder did not answer in time: {prompt} is open in the app and waits for the user, and every call waits behind it; ask the user to answer it in the app, then try again"),
            None => String::from(LATE),
        }
    }
}

pub struct Call {
    pub tool: String,
    pub args: Json,
    reply: Sender<Reply>,
    state: Arc<AtomicU8>,
    landing: Arc<Mutex<Option<(String, Instant)>>>,
}

impl Call {
    pub fn new(tool: &str, args: Json) -> (Call, Waiting) {
        let (reply, replied) = mpsc::channel();
        let (state, landing) = (Arc::new(AtomicU8::new(WAITING)), Arc::new(Mutex::new(None)));
        (Call { tool: String::from(tool), args, reply, state: state.clone(), landing: landing.clone() }, Waiting { replied, state, landing })
    }

    pub fn awaited(&self) -> bool {
        self.state.load(Ordering::SeqCst) != ABANDONED
    }

    pub fn claim(&self) -> bool {
        self.state.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |state| matches!(state, WAITING | LANDING).then_some(CLAIMED)).is_ok()
    }

    pub fn release(&self) {
        let _ = self.state.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |state| matches!(state, CLAIMED | LANDING).then_some(WAITING));
    }

    pub fn walking(&self) -> Walking {
        let _ = self.state.compare_exchange(CLAIMED, WALKING, Ordering::SeqCst, Ordering::SeqCst);
        Walking { state: self.state.clone() }
    }

    pub fn lands(&self, doing: String) {
        self.lags(format!("{doing} was still unconfirmed after {} s and may yet land; library shows whether it has", LAND_PATIENCE.as_secs()));
    }

    pub fn renders(&self, doing: &str, then: &str) {
        self.lags(format!("{doing} was still running after {} s and {then}", LAND_PATIENCE.as_secs()));
    }

    fn lags(&self, late: String) {
        *self.landing.lock().unwrap_or_else(PoisonError::into_inner) = Some((late, Instant::now()));
        let _ = self.state.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |state| matches!(state, WAITING | CLAIMED).then_some(LANDING));
    }

    pub fn answer(self, reply: Reply) {
        let _ = self.reply.send(reply);
    }
}

pub struct Walking {
    state: Arc<AtomicU8>,
}

impl Walking {
    pub fn ended(&self) {
        let _ = self.state.compare_exchange(WALKING, WALKED, Ordering::SeqCst, Ordering::SeqCst);
    }
}

pub struct Waiting {
    replied: Receiver<Reply>,
    state: Arc<AtomicU8>,
    landing: Arc<Mutex<Option<(String, Instant)>>>,
}

impl Waiting {
    pub fn reply(self, patience: Duration, pulse: &Pulse) -> Reply {
        let (since, asked) = (pulse.ticks(), Instant::now());
        let mut wait = patience;
        loop {
            match self.replied.recv_timeout(wait) {
                Ok(reply) => return reply,
                Err(RecvTimeoutError::Disconnected) => return Reply::refused(CLOSED),
                Err(RecvTimeoutError::Timeout) => {
                    let landing = self.landing.lock().unwrap_or_else(PoisonError::into_inner).clone();
                    if let Some((late, begun)) = landing.filter(|_| self.state.load(Ordering::SeqCst) == LANDING) {
                        match LAND_PATIENCE.checked_sub(begun.elapsed()).filter(|left| !left.is_zero()) {
                            Some(left) => wait = left,
                            None if self.abandoned(LANDING) => return Reply::refused(format!("Baking Powder did not answer in time: {late}")),
                            None => wait = CLAIM_PATIENCE,
                        }
                        continue;
                    }
                    let walk_left = WALK_PATIENCE.checked_sub(asked.elapsed()).filter(|left| !left.is_zero());
                    match (self.state.load(Ordering::SeqCst), walk_left) {
                        (WALKING | WALKED, Some(left)) => wait = left,
                        (WAITING, _) if self.abandoned(WAITING) => return Reply::refused(pulse.late(pulse.ticks() == since)),
                        (WALKING, None) if self.abandoned(WALKING) => return Reply::refused(format!("Baking Powder did not answer in time: the library walk or file read was still running after {} s and is stopped; walk less: give path a folder further down, depth fewer levels, or kind, as kind folder walks folders alone and reads no file; a project too large to read in that time is one for the user to open, read then giving it", WALK_PATIENCE.as_secs())),
                        (WALKED, None) if self.abandoned(WALKED) => return Reply::refused(pulse.late(true)),
                        _ => wait = CLAIM_PATIENCE,
                    }
                }
            }
        }
    }

    fn abandoned(&self, from: u8) -> bool {
        self.state.compare_exchange(from, ABANDONED, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

pub struct Reply {
    pub text: String,
    pub aside: Option<String>,
    pub audio: Option<String>,
    pub failed: bool,
}

impl Reply {
    pub fn ok(text: impl Into<String>) -> Reply {
        Reply { text: text.into(), aside: None, audio: None, failed: false }
    }

    pub fn refused(text: impl Into<String>) -> Reply {
        Reply { text: text.into(), aside: None, audio: None, failed: true }
    }
}

pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    asking: Arc<AtomicBool>,
    active: Arc<Mutex<Option<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn ask(&self, asking: bool) {
        self.asking.store(asking, Ordering::Relaxed);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        self.stop.store(true, Ordering::Relaxed);
        if let Some(stream) = active.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        drop(active);
        let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), POKE);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn listen(port: u16, asking: bool, pulse: Arc<Pulse>, files: Arc<Held>) -> Option<(Server, Receiver<Call>)> {
    let listener = TcpListener::bind(("127.0.0.1", port)).ok()?;
    let (calls, received) = mpsc::channel();
    let (stop, active, asking) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(asking)));
    let (stopping, held, asked) = (stop.clone(), active.clone(), asking.clone());
    let thread = std::thread::Builder::new()
        .name(String::from("bp-mcp"))
        .spawn(move || {
            for stream in listener.incoming() {
                let mut watched = held.lock().unwrap_or_else(PoisonError::into_inner);
                if stopping.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = stream else {
                    continue;
                };
                *watched = stream.try_clone().ok();
                drop(watched);
                http::answer(stream, asked.load(Ordering::Relaxed), &files, &|tool, args| forward(&calls, &pulse, tool, args));
                *held.lock().unwrap_or_else(PoisonError::into_inner) = None;
            }
        })
        .ok()?;
    Some((Server { port, stop, asking, active, thread: Some(thread) }, received))
}

fn forward(calls: &Sender<Call>, pulse: &Pulse, tool: &str, args: &Json) -> Reply {
    let (call, waiting) = Call::new(tool, args.clone());
    if calls.send(call).is_err() {
        return Reply::refused(CLOSED);
    }
    waiting.reply(if [LISTEN, EXPORT, SWELL, BOUNCE, FLATTEN_TOOL, DUCK, HEADROOM].contains(&tool) { RENDER_PATIENCE } else { PATIENCE }, pulse)
}

pub fn object(fields: Vec<(&str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(key, value)| (String::from(key), value)).collect())
}

pub fn text(text: &str) -> Json {
    Json::String(String::from(text))
}
