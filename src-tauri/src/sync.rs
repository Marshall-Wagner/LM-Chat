// Syncs chats, translations, assistants and servers with the Android app over the home network.
// Nothing goes through a server on the internet.
//
// To pair, the phone scans a QR code or the user types the same code. It has the address of
// this computer and a secret that works once. Then the phone gets a key of its own, which
// both keep. Connections use the Noise protocol (NNpsk0): only someone with the key can
// connect, and recorded connections can't be read even if the key leaks later.
//
// The other side is in the Android app, in SyncChannel.java and Sync.kt.

use crate::backup::device_name;
use crate::crypto;
use crate::db::now_ms;
use crate::exchange::{self, Counts, From, Manifest, Record};
use crate::servers::{Known, Servers, SYNC_KEYS};
use crate::vault::Store;
use crate::{in_background, open_keyring, open_keyring_to_read, AppState};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpStream, UdpSocket};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};
use tokio::net::{TcpListener, UdpSocket as AsyncUdpSocket};
use tokio::sync::{oneshot, Semaphore};

const ON: &str = "sync_on";
/// Secrets of paired phones are called this and their id.
const PHONE: &str = "phone:";

const PORT: u16 = 47113;
/// Tests of the whole app are built with LMCHAT_LOOPBACK, so that Windows doesn't ask about its firewall.
const LISTEN_ON: Ipv4Addr = match option_env!("LMCHAT_LOOPBACK") {
    Some(_) => Ipv4Addr::LOCALHOST,
    None => Ipv4Addr::UNSPECIFIED,
};
const START: &[u8; 5] = b"LMCS\x01";
/// A phone asks where the computer is, which can have got another address.
const FIND: &[u8; 5] = b"LMCF\x01";
const FOUND: &[u8; 5] = b"LMCA\x01";
const ID_LEN: usize = 16;
const PATTERN: &str = "Noise_NNpsk0_25519_AESGCM_SHA256";
const MAX_MESSAGE: usize = 65535;
const TAG_LEN: usize = 16;

/// How long a code for pairing can be used
const PAIRING_TIME: Duration = Duration::from_secs(5 * 60);

/// Until the phone has shown that it has the key
const SHORT_WAIT: Duration = Duration::from_secs(10);
/// After that, it may have a lot to save.
const LONG_WAIT: Duration = Duration::from_secs(120);

// The first byte of the answer
const WELCOME: u8 = 0;
const NOT_PAIRED: u8 = 1;
const LOCKED: u8 = 2;

/// An offer to pair, while its code is on the screen
struct Offer {
    id: [u8; ID_LEN],
    key: [u8; 32],
    until: Instant,
}

impl Offer {
    fn new(secret: &[u8]) -> Self {
        let id = crypto::expand(secret, b"lmchat-pairing-id-v1");
        Self {
            id: id[..ID_LEN].try_into().expect("it is long enough"),
            key: crypto::expand(secret, b"lmchat-pairing-key-v1"),
            until: Instant::now() + PAIRING_TIME,
        }
    }
}

#[derive(Default)]
pub struct Syncing {
    offer: Mutex<Option<Offer>>,
    listening: Mutex<Option<Listening>>,
}

struct Listening {
    port: u16,
    /// Dropping it ends the listening.
    _stop: oneshot::Sender<()>,
}

/// What is saved about a paired phone
#[derive(Serialize, Deserialize)]
struct Phone {
    name: String,
    key: String,
    last: Option<i64>,
    #[serde(default)]
    servers: Known,
}

// The connection

/// Encrypts everything in both directions. What is written is sent with `flush`.
struct Channel<S: Read + Write> {
    stream: S,
    noise: snow::TransportState,
    out: Vec<u8>,
    inbox: Vec<u8>,
    at: usize,
}

impl<S: Read + Write> Channel<S> {
    fn new(stream: S, noise: snow::TransportState) -> Self {
        Self { stream, noise, out: Vec::new(), inbox: Vec::new(), at: 0 }
    }

    fn send_block(&mut self) -> io::Result<()> {
        let mut sealed = vec![0u8; self.out.len() + TAG_LEN];
        let length = self.noise.write_message(&self.out, &mut sealed).map_err(io::Error::other)?;
        self.out.clear();
        write_message(&mut self.stream, &sealed[..length])
    }

    fn put(&mut self, record: &Record) -> Result<(), String> {
        exchange::write_record(self, record)
    }

    fn next(&mut self) -> Result<Record, String> {
        exchange::read_record(self)?.ok_or_else(|| "The connection ended too early.".into())
    }
}

impl<S: Read + Write> Write for Channel<S> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.out.len() == MAX_MESSAGE - TAG_LEN {
            self.send_block()?;
        }
        let fits = bytes.len().min(MAX_MESSAGE - TAG_LEN - self.out.len());
        self.out.extend_from_slice(&bytes[..fits]);
        Ok(fits)
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.out.is_empty() {
            self.send_block()?;
        }
        self.stream.flush()
    }
}

impl<S: Read + Write> Read for Channel<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.at == self.inbox.len() {
            let sealed = read_message(&mut self.stream)?;
            let mut plain = vec![0u8; sealed.len()];
            let length = self.noise.read_message(&sealed, &mut plain).map_err(io::Error::other)?;
            plain.truncate(length);
            (self.inbox, self.at) = (plain, 0);
        }
        let count = buffer.len().min(self.inbox.len() - self.at);
        buffer[..count].copy_from_slice(&self.inbox[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

fn write_message(stream: &mut impl Write, message: &[u8]) -> io::Result<()> {
    let length = u16::try_from(message.len()).map_err(io::Error::other)?;
    stream.write_all(&[&length.to_be_bytes()[..], message].concat())
}

fn read_message(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0u8; 2];
    stream.read_exact(&mut length)?;
    let mut message = vec![0u8; u16::from_be_bytes(length).into()];
    stream.read_exact(&mut message)?;
    Ok(message)
}

enum Peer {
    New,
    Known { secret: String, phone: Phone },
}

/// The start of a connection, up to where the phone has shown that it may have the key. It
/// could still be a recording, which ends with the first thing it can't encrypt.
fn welcome<S: Read + Write>(state: &Mutex<Store>, offer: &Mutex<Option<Offer>>, mut stream: S) -> Result<(Channel<S>, Peer), String> {
    let text = |e: io::Error| e.to_string();
    let mut start = [0u8; START.len() + ID_LEN];
    stream.read_exact(&mut start).map_err(text)?;
    let first = read_message(&mut stream).map_err(text)?;
    let id = start.strip_prefix(START).ok_or("this is not the Android app")?;

    let offered = offer.lock().unwrap().as_ref().filter(|o| o.id == id && o.until > Instant::now()).map(|o| o.key);
    let (key, peer) = match offered {
        Some(key) => (key, Peer::New),
        None => {
            let secret = format!("{PHONE}{}", crypto::hex(id));
            let found = {
                let store = state.lock().unwrap();
                let known = store.db.list_secrets()?.iter().any(|(name, _)| *name == secret);
                if known && !store.status().unlocked {
                    let _ = stream.write_all(&[LOCKED]);
                    return Err("LM Chat is locked".into());
                }
                store.secret(&secret)?
            };
            let Some(found) = found else {
                let _ = stream.write_all(&[NOT_PAIRED]);
                return Err("this phone is not paired".into());
            };
            let phone: Phone = serde_json::from_str(&found).map_err(|e| e.to_string())?;
            let key = crypto::unhex(&phone.key)?.try_into().map_err(|_| "the saved key is damaged")?;
            (key, Peer::Known { secret, phone })
        }
    };

    let odd = |e: snow::Error| e.to_string();
    let pattern = PATTERN.parse().map_err(odd)?;
    let mut noise = snow::Builder::new(pattern).psk(0, &key).and_then(|b| b.prologue(&start)).and_then(|b| b.build_responder()).map_err(odd)?;
    let mut buffer = [0u8; 256];
    noise.read_message(&first, &mut buffer).map_err(|_| "the phone has the wrong key")?;
    let length = noise.write_message(&[], &mut buffer).map_err(odd)?;
    stream.write_all(&[WELCOME]).map_err(text)?;
    write_message(&mut stream, &buffer[..length]).map_err(text)?;
    Ok((Channel::new(stream, noise.into_transport_mode().map_err(odd)?), peer))
}

#[derive(Debug)]
enum Happened {
    Paired { device: String },
    Synced { device: String, counts: Counts },
}

fn serve<S: Read + Write>(state: &Mutex<Store>, offer: &Mutex<Option<Offer>>, stream: S, known: impl FnOnce(&S)) -> Result<Happened, String> {
    let (mut channel, peer) = welcome(state, offer, stream)?;
    let Record::Hello { version, device, pairs } = channel.next()? else { return Err("the phone didn't say hello".into()) };
    known(&channel.stream);
    let result = if version > exchange::VERSION {
        Err("LM Chat on the computer is too old for this. Update it first.".into())
    } else {
        match peer {
            Peer::New if pairs => pair(state, offer, &mut channel, &device),
            Peer::Known { secret, phone } if !pairs => exchange_all(state, &mut channel, &secret, phone),
            _ => Err("The phone asked for something else than expected.".to_string()),
        }
    };
    if let Err(message) = &result {
        // It may be gone already.
        let _ = channel.put(&Record::Failed { message: message.clone() }).and_then(|()| channel.flush().map_err(|e| e.to_string()));
    }
    result
}

fn pair<S: Read + Write>(state: &Mutex<Store>, offer: &Mutex<Option<Offer>>, channel: &mut Channel<S>, device: &str) -> Result<Happened, String> {
    // The code works only once.
    offer.lock().unwrap().take().ok_or("This code was used already.")?;
    let name: String = device.chars().filter(|c| !c.is_control()).take(60).collect();
    let name = if name.trim().is_empty() { "Phone".to_string() } else { name };
    let (mut id, mut key) = ([0u8; ID_LEN], [0u8; 32]);
    rand::thread_rng().fill_bytes(&mut id);
    rand::thread_rng().fill_bytes(&mut key);
    let (id, key) = (crypto::hex(&id), crypto::hex(&key));
    channel.put(&Record::Paired { id: id.clone(), key: key.clone(), device: device_name() })?;
    channel.flush().map_err(|e| e.to_string())?;
    // The phone has saved it now.
    let Record::Done = channel.next()? else { return Err("Pairing did not work. Try again.".into()) };
    let phone = Phone { name: name.clone(), key, last: None, servers: Known::new() };
    state.lock().unwrap().save_secret(&format!("{PHONE}{id}"), &serde_json::to_string(&phone).map_err(|e| e.to_string())?)?;
    channel.put(&Record::Done)?;
    channel.flush().map_err(|e| e.to_string())?;
    Ok(Happened::Paired { device: name })
}

/// The phone says what it has, gets what it is missing, and then sends what this computer is missing.
fn exchange_all<S: Read + Write>(state: &Mutex<Store>, channel: &mut Channel<S>, secret: &str, phone: Phone) -> Result<Happened, String> {
    let Record::Manifest(theirs) = channel.next()? else { return Err("The phone didn't say what it has.".into()) };
    let mut counts = state.lock().unwrap().apply_deletions(&theirs.deleted)?;
    let mut servers = Servers::new(&state.lock().unwrap(), phone.servers, own_addresses())?;
    let (ours, our_servers) = {
        let store = state.lock().unwrap();
        (store.manifest()?, servers.records(&store)?)
    };
    channel.put(&Record::Manifest(Manifest { keys: servers.with_keys, ..ours }))?;
    // Before the chats, which use them
    for server in &our_servers {
        channel.put(server)?;
    }
    exchange::send_missing(state, &theirs, &mut |record| channel.put(record))?;
    channel.put(&Record::Done)?;
    channel.flush().map_err(|e| e.to_string())?;

    let mut new_servers = Counts::default();
    counts.add(exchange::merge(state, From::Device, &mut || loop {
        match channel.next()? {
            Record::Server { name, address, kind, key } => {
                new_servers.add(servers.take(&state.lock().unwrap(), &name, &address, &kind, key.as_deref())?);
            }
            other => return Ok(Some(other)),
        }
    })?);
    counts.add(new_servers);
    channel.put(&Record::Report { counts })?;
    channel.flush().map_err(|e| e.to_string())?;

    let phone = Phone { last: Some(now_ms()), servers: servers.known, ..phone };
    let store = state.lock().unwrap();
    // Not if it was removed in the meantime
    if store.db.list_secrets()?.iter().any(|(name, _)| name == secret) {
        store.save_secret(secret, &serde_json::to_string(&phone).map_err(|e| e.to_string())?)?;
    }
    Ok(Happened::Synced { device: phone.name, counts })
}

// Listening

/// Whether an address is on this computer or in the home network
fn is_near(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(_) => false,
    }
}

fn answer(app: &tauri::AppHandle, stream: TcpStream) -> Result<(), String> {
    let wait = |stream: &TcpStream, time| stream.set_read_timeout(Some(time)).and_then(|()| stream.set_write_timeout(Some(time)));
    wait(&stream, SHORT_WAIT).map_err(|e| e.to_string())?;
    let _ = stream.set_nodelay(true);
    let syncing = app.state::<Syncing>();
    let happened = serve(&app.state::<AppState>(), &syncing.offer, stream, |s| drop(wait(s, LONG_WAIT)))?;
    let _ = match happened {
        Happened::Paired { device } => app.emit("paired", serde_json::json!({ "device": device })),
        Happened::Synced { device, counts } => app.emit("synced", serde_json::json!({ "device": device, "counts": counts })),
    };
    Ok(())
}

/// The answer for a paired phone that asks where this computer is. Nobody else gets one.
fn answer_question(state: &Mutex<Store>, question: &[u8], port: u16) -> Option<Vec<u8>> {
    let id = question.strip_prefix(FIND).filter(|id| id.len() == ID_LEN)?;
    let secret = format!("{PHONE}{}", crypto::hex(id));
    let is_paired = state.lock().unwrap().db.list_secrets().ok()?.iter().any(|(name, _)| *name == secret);
    is_paired.then(|| [&FOUND[..], id, &port.to_be_bytes()].concat())
}

async fn listen(app: &tauri::AppHandle) -> Result<u16, String> {
    let syncing = app.state::<Syncing>();
    if let Some(listening) = &*syncing.listening.lock().unwrap() {
        return Ok(listening.port);
    }
    let mut found = None;
    for port in PORT..PORT + 5 {
        if let Ok(listener) = TcpListener::bind((LISTEN_ON, port)).await {
            found = Some((listener, port));
            break;
        }
    }
    let (listener, port) = found.ok_or("LM Chat could not open a port for syncing. Other programs use them.")?;
    // Without this one, phones still find the computer at its last address.
    let questions = AsyncUdpSocket::bind((LISTEN_ON, PORT)).await.ok();
    let (stop, mut stopped) = oneshot::channel();
    *syncing.listening.lock().unwrap() = Some(Listening { port, _stop: stop });

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // Enough for a household, and few enough that nobody can keep this computer busy.
        let slots = Arc::new(Semaphore::new(4));
        let mut question = [0u8; 64];
        loop {
            let connection = tokio::select! {
                _ = &mut stopped => return,
                connection = listener.accept() => connection,
                asked = next_question(&questions, &mut question) => {
                    if let Ok((length, from)) = asked {
                        let answer = answer_question(&app.state::<AppState>(), &question[..length], port).filter(|_| is_near(from.ip()));
                        if let (Some(answer), Some(socket)) = (answer, &questions) {
                            let _ = socket.send_to(&answer, from).await;
                        }
                    }
                    continue;
                }
            };
            let Ok((stream, from)) = connection else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            };
            let Some(slot) = Some(slots.clone()).filter(|_| is_near(from.ip())).and_then(|s| s.try_acquire_owned().ok()) else { continue };
            let Ok(stream) = stream.into_std().and_then(|s| s.set_nonblocking(false).map(|()| s)) else { continue };
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let _slot = slot;
                if let Err(e) = answer(&app, stream) {
                    eprintln!("sync: {e}");
                }
            });
        }
    });
    Ok(port)
}

async fn next_question(socket: &Option<AsyncUdpSocket>, buffer: &mut [u8]) -> io::Result<(usize, std::net::SocketAddr)> {
    match socket {
        Some(socket) => socket.recv_from(buffer).await,
        None => std::future::pending().await,
    }
}

/// At the start of the app
pub async fn resume(app: tauri::AppHandle) {
    let on = app.state::<AppState>().lock().unwrap().db.get_setting(ON);
    if on.is_ok_and(|v| v.as_deref() == Some("1")) {
        if let Err(e) = listen(&app).await {
            eprintln!("sync: {e}");
        }
    }
}

// Pairing

/// The addresses of this computer in the home network. The most likely one comes first.
fn own_addresses() -> Vec<Ipv4Addr> {
    // Nothing is sent. The system only tells which address it would use to reach the internet.
    let main = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).and_then(|()| s.local_addr()))
        .map(|a| a.ip());
    let mut found: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if ip.is_private() => Some(ip),
            _ => None,
        })
        .collect();
    found.sort_by_key(|ip| (Ok(IpAddr::V4(*ip)) != main.as_ref().map(|m| *m).map_err(|_| ()), ip.octets()[0] != 192, *ip));
    found.dedup();
    found.truncate(4);
    found
}

/// Without letters that look like digits
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

fn base32(bytes: &[u8]) -> String {
    let (mut text, mut bits, mut count) = (String::new(), 0u32, 0);
    for byte in bytes {
        bits = bits << 8 | u32::from(*byte);
        count += 8;
        while count >= 5 {
            count -= 5;
            text.push(ALPHABET[(bits >> count & 31) as usize].into());
        }
    }
    if count > 0 {
        text.push(ALPHABET[(bits << (5 - count) & 31) as usize].into());
    }
    text
}

/// Address, port and secret in one code of 28 characters. The last byte is for finding typing errors.
fn pairing_code(address: Ipv4Addr, port: u16, secret: &[u8; 10]) -> String {
    let mut bytes = [&address.octets()[..], &port.to_be_bytes(), secret].concat();
    bytes.push(Sha256::digest(&bytes)[0]);
    base32(&bytes)
}

/// The dark squares of a QR code as an SVG path, and how many there are in a row.
fn qr(text: &str) -> Result<(String, i32), String> {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).map_err(|e| e.to_string())?;
    let size = code.size();
    let mut path = String::new();
    for y in 0..size {
        for x in (0..size).filter(|x| code.get_module(*x, y)) {
            path.push_str(&format!("M{x} {y}h1v1h-1z"));
        }
    }
    Ok((path, size))
}

// For the window

#[derive(Serialize)]
pub struct PhoneInfo {
    id: String,
    name: String,
    last: Option<i64>,
}

#[derive(Serialize)]
pub struct SyncStatus {
    on: bool,
    /// Whether API keys are synced as well
    keys: bool,
    phones: Vec<PhoneInfo>,
}

#[tauri::command]
pub async fn sync_status(state: State<'_, AppState>, syncing: State<'_, Syncing>) -> Result<SyncStatus, String> {
    open_keyring_to_read(&state).await?;
    let store = state.lock().unwrap();
    let mut phones = Vec::new();
    for (name, _) in store.db.list_secrets()? {
        let Some(id) = name.strip_prefix(PHONE) else { continue };
        // One that can't be read is still shown, so that it can be removed.
        let phone = store.secret(&name).ok().flatten().and_then(|p| serde_json::from_str::<Phone>(&p).ok());
        phones.push(PhoneInfo {
            id: id.into(),
            last: phone.as_ref().and_then(|p| p.last),
            name: phone.map_or_else(|| "Phone that must be paired again".into(), |p| p.name),
        });
    }
    let on = syncing.listening.lock().unwrap().is_some();
    let keys = store.db.get_setting(SYNC_KEYS)?.as_deref() == Some("1");
    Ok(SyncStatus { on, keys, phones })
}

#[tauri::command]
pub fn sync_set_keys(state: State<AppState>, on: bool) -> Result<(), String> {
    state.lock().unwrap().db.set_setting(SYNC_KEYS, if on { "1" } else { "0" })
}

#[tauri::command]
pub async fn sync_set_on(app: tauri::AppHandle, state: State<'_, AppState>, syncing: State<'_, Syncing>, on: bool) -> Result<(), String> {
    if on {
        listen(&app).await?;
    } else {
        syncing.offer.lock().unwrap().take();
        syncing.listening.lock().unwrap().take();
    }
    state.lock().unwrap().db.set_setting(ON, if on { "1" } else { "0" })
}

#[derive(Serialize)]
pub struct PairingCode {
    /// To type, in groups of four
    code: String,
    /// To scan
    path: String,
    size: i32,
    minutes: u64,
}

/// Offer to pair with a phone. An earlier offer no longer counts.
#[tauri::command]
pub async fn sync_pair(app: tauri::AppHandle, syncing: State<'_, Syncing>) -> Result<PairingCode, String> {
    // The key of the phone will be saved without the user at the computer.
    let plain = !app.state::<AppState>().lock().unwrap().status().enabled;
    open_keyring(plain).await;
    let port = listen(&app).await?;
    let addresses = in_background(|| Ok(own_addresses())).await?;
    let first = *addresses.first().ok_or("This computer is not connected to a home network.")?;
    let mut secret = [0u8; 10];
    rand::thread_rng().fill_bytes(&mut secret);
    let code = pairing_code(first, port, &secret);
    let others: String = addresses[1..].iter().map(|a| format!("/{a}")).collect();
    let (path, size) = qr(&format!("LMCHAT:{code}{others}"))?;
    *syncing.offer.lock().unwrap() = Some(Offer::new(&secret));
    let groups: Vec<&str> = (0..code.len()).step_by(4).map(|i| &code[i..i + 4]).collect();
    Ok(PairingCode { code: groups.join(" "), path, size, minutes: PAIRING_TIME.as_secs() / 60 })
}

/// The code is no longer on the screen.
#[tauri::command]
pub fn sync_stop_pairing(syncing: State<Syncing>) {
    syncing.offer.lock().unwrap().take();
}

#[tauri::command]
pub fn sync_forget(state: State<AppState>, id: String) -> Result<(), String> {
    state.lock().unwrap().db.delete_secret(&format!("{PHONE}{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::TempDb;
    use std::net::TcpListener;
    use std::thread;

    /// The side of the phone, with the same library. That the one in the Android app fits is
    /// tested there, and by hand with `serve_for_a_phone`.
    fn connect(stream: TcpStream, id: &[u8], key: &[u8; 32]) -> Result<Channel<TcpStream>, u8> {
        let mut stream = stream;
        let start = [&START[..], id].concat();
        let builder = snow::Builder::new(PATTERN.parse().unwrap()).psk(0, key).unwrap().prologue(&start).unwrap();
        let mut noise = builder.build_initiator().unwrap();
        let mut buffer = [0u8; 256];
        let length = noise.write_message(&[], &mut buffer).unwrap();
        stream.write_all(&start).unwrap();
        write_message(&mut stream, &buffer[..length]).unwrap();
        let mut answer = [0u8];
        stream.read_exact(&mut answer).map_err(|_| 255)?;
        if answer[0] != WELCOME {
            return Err(answer[0]);
        }
        noise.read_message(&read_message(&mut stream).unwrap(), &mut buffer).unwrap();
        Ok(Channel::new(stream, noise.into_transport_mode().unwrap()))
    }

    struct Computer {
        state: Arc<Mutex<Store>>,
        offer: Arc<Mutex<Option<Offer>>>,
        listener: TcpListener,
    }

    impl Computer {
        fn new(tmp: &TempDb) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            Self { state: Arc::new(Mutex::new(Store::new(tmp.open()).unwrap())), offer: Arc::default(), listener }
        }

        /// Answer one connection, which `phone` makes.
        fn meet<T>(&self, phone: impl FnOnce(TcpStream) -> T) -> (Result<Happened, String>, T) {
            let address = self.listener.local_addr().unwrap();
            let (state, offer, listener) = (self.state.clone(), self.offer.clone(), self.listener.try_clone().unwrap());
            let computer = thread::spawn(move || {
                let stream = listener.accept().unwrap().0;
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                serve(&state, &offer, stream, |_| {})
            });
            let stream = TcpStream::connect(address).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let result = phone(stream);
            (computer.join().unwrap(), result)
        }

        fn offer(&self, secret: &[u8]) {
            *self.offer.lock().unwrap() = Some(Offer::new(secret));
        }

        /// Returns the id and key of the phone.
        fn pair(&self) -> (Vec<u8>, [u8; 32]) {
            self.offer(b"0123456789");
            let offer = Offer::new(b"0123456789");
            let (happened, phone) = self.meet(|stream| {
                let mut channel = connect(stream, &offer.id, &offer.key).unwrap();
                channel.put(&Record::Hello { version: 1, device: "Pixel\n 9".into(), pairs: true }).unwrap();
                channel.flush().unwrap();
                let Record::Paired { id, key, .. } = channel.next().unwrap() else { panic!() };
                channel.put(&Record::Done).unwrap();
                channel.flush().unwrap();
                assert_eq!(channel.next().unwrap(), Record::Done);
                (crypto::unhex(&id).unwrap(), crypto::unhex(&key).unwrap().try_into().unwrap())
            });
            assert!(matches!(happened, Ok(Happened::Paired { device }) if device == "Pixel 9"));
            phone
        }
    }

    fn sync(phone: &Mutex<Store>, stream: TcpStream, id: &[u8], key: &[u8; 32]) -> Result<(Counts, Counts), String> {
        let mut channel = connect(stream, id, key).map_err(|e| e.to_string())?;
        channel.put(&Record::Hello { version: 1, device: "Pixel 9".into(), pairs: false })?;
        let ours = phone.lock().unwrap().manifest()?;
        channel.put(&Record::Manifest(ours))?;
        channel.flush().map_err(|e| e.to_string())?;
        let theirs = match channel.next()? {
            Record::Manifest(theirs) => theirs,
            Record::Failed { message } => return Err(message),
            other => panic!("{other:?}"),
        };
        let mut counts = phone.lock().unwrap().apply_deletions(&theirs.deleted)?;
        counts.add(exchange::merge(phone, From::Device, &mut || channel.next().map(Some))?);
        for p in phone.lock().unwrap().db.list_providers()? {
            channel.put(&Record::Server { name: p.name, address: p.base_url, kind: p.kind, key: theirs.keys.then(|| "sk-phone".into()) })?;
        }
        exchange::send_missing(phone, &theirs, &mut |r| channel.put(r))?;
        channel.put(&Record::Done)?;
        channel.flush().map_err(|e| e.to_string())?;
        let Record::Report { counts: on_computer } = channel.next()? else { panic!() };
        Ok((counts, on_computer))
    }

    #[test]
    fn pairs_and_syncs() {
        let (a, b) = (TempDb::new("net-computer"), TempDb::new("net-phone"));
        let computer = Computer::new(&a);
        let phone = Mutex::new(Store::new(b.open()).unwrap());
        computer.state.lock().unwrap().setup("maple canyon orbit").unwrap();
        let (id, key) = computer.pair();
        assert!(computer.offer.lock().unwrap().is_none(), "the code can't be used again");

        let long = "A long message \u{1F600} ".repeat(20_000); // needs several blocks
        {
            let store = computer.state.lock().unwrap();
            let chat = store.db.add_conversation("From the computer", "", "chat").unwrap();
            store.db.add_message(chat, "user", &store.enc(&long).unwrap()).unwrap();
            let store = phone.lock().unwrap();
            let chat = store.db.add_conversation("From the phone", "", "chat").unwrap();
            store.db.add_message(chat, "user", "hi").unwrap();
        }
        let (happened, counts) = computer.meet(|stream| sync(&phone, stream, &id, &key));
        let one = Counts { chats: 1, messages: 1, ..Counts::default() };
        assert_eq!(counts, Ok((one, one)));
        assert!(matches!(happened, Ok(Happened::Synced { device, counts }) if device == "Pixel 9" && counts == one));
        assert_eq!(phone.lock().unwrap().db.list_messages(2).unwrap()[0].content_enc, long);
        let (_, counts) = computer.meet(|stream| sync(&phone, stream, &id, &key));
        assert_eq!(counts, Ok(Default::default()));

        // A server of the phone comes before the chat that uses it. The phone remembers nothing in this test.
        {
            let store = phone.lock().unwrap();
            let server = store.db.add_provider("Online", "https://api.example.com/v1", "", "openai-compatible").unwrap();
            let chat = store.db.add_conversation("With a server", "", "chat").unwrap();
            store.db.patch_conversation(chat, None, None, Some(server), Some("large"), None, None).unwrap();
            store.db.add_message(chat, "user", "hi").unwrap();
        }
        computer.state.lock().unwrap().db.set_setting(SYNC_KEYS, "1").unwrap();
        let (_, counts) = computer.meet(|stream| sync(&phone, stream, &id, &key));
        assert_eq!(counts, Ok((Counts::default(), Counts { servers: 1, ..one })));
        {
            let store = computer.state.lock().unwrap();
            let server = store.db.list_providers().unwrap().remove(0);
            assert_eq!((server.name.as_str(), store.dec_key(&server.api_key_enc).unwrap().as_str()), ("Online", "sk-phone"));
            assert!(crate::crypto::looks_encrypted(&server.api_key_enc));
            let chat = store.db.list_conversations().unwrap().into_iter().find(|c| c.title == "With a server").unwrap();
            assert_eq!(chat.provider_id, Some(server.id));
            store.db.delete_provider(server.id).unwrap();
        }
        let (_, counts) = computer.meet(|stream| sync(&phone, stream, &id, &key));
        assert_eq!(counts, Ok(Default::default()), "a deleted server stays deleted");
        let secret = computer.state.lock().unwrap().secret(&format!("{PHONE}{}", crypto::hex(&id))).unwrap().unwrap();
        assert!(serde_json::from_str::<Phone>(&secret).unwrap().last.is_some());

        computer.state.lock().unwrap().lock();
        let (_, answer) = computer.meet(|stream| connect(stream, &id, &key).err());
        assert_eq!(answer, Some(LOCKED));
        let question = [&FIND[..], &id].concat();
        assert_eq!(answer_question(&computer.state, &question, 47114), Some([b"LMCA\x01", &id[..], &[0xb8, 0x0a]].concat()));
        assert_eq!(answer_question(&computer.state, &question[..20], 47114), None);
        computer.state.lock().unwrap().unlock("maple canyon orbit").unwrap();
        computer.state.lock().unwrap().db.delete_secret(&format!("{PHONE}{}", crypto::hex(&id))).unwrap();
        let (_, answer) = computer.meet(|stream| connect(stream, &id, &key).err());
        assert_eq!(answer, Some(NOT_PAIRED));
        assert_eq!(answer_question(&computer.state, &question, 47114), None);
    }

    #[test]
    fn strangers_get_nothing() {
        let tmp = TempDb::new("net-strangers");
        let computer = Computer::new(&tmp);
        let (id, key) = computer.pair();
        // The right id, which can be seen in the network, but not the key
        let (happened, answer) = computer.meet(|stream| connect(stream, &id, &[9; 32]).err());
        assert_eq!((happened.unwrap_err().as_str(), answer), ("the phone has the wrong key", Some(255)));

        // A recorded start gets an answer, but nothing that follows can be right.
        let mut recorded = Vec::new();
        let _ = computer.meet(|stream| {
            struct Recorder(TcpStream, Vec<u8>);
            impl Write for Recorder {
                fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                    self.1.extend_from_slice(bytes);
                    self.0.write(bytes)
                }
                fn flush(&mut self) -> io::Result<()> {
                    self.0.flush()
                }
            }
            let start = [&START[..], &id].concat();
            let mut noise = snow::Builder::new(PATTERN.parse().unwrap()).psk(0, &key).unwrap().prologue(&start).unwrap().build_initiator().unwrap();
            let mut buffer = [0u8; 256];
            let length = noise.write_message(&[], &mut buffer).unwrap();
            let mut out = Recorder(stream, Vec::new());
            out.write_all(&start).unwrap();
            write_message(&mut out, &buffer[..length]).unwrap();
            recorded = out.1;
        });
        let (happened, _) = computer.meet(|mut stream| {
            stream.write_all(&recorded).unwrap();
            let mut answer = [0u8];
            stream.read_exact(&mut answer).unwrap();
            assert_eq!(answer[0], WELCOME);
            read_message(&mut stream).unwrap();
            write_message(&mut stream, &[0u8; 60]).unwrap();
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest);
            assert!(rest.is_empty());
        });
        assert!(happened.is_err());

        // Something else than the app, and a code that is no longer offered
        let (happened, _) = computer.meet(|mut stream| stream.write_all(&[&b"GET / HTTP/1.1\r\nHost: 192.168.1.20\r\n"[..], &[0; 20000]].concat()));
        assert!(happened.is_err());
        let offer = Offer::new(b"0123456789");
        let (_, answer) = computer.meet(|stream| connect(stream, &offer.id, &offer.key).err());
        assert_eq!(answer, Some(NOT_PAIRED));
        computer.offer(b"0123456789");
        computer.offer.lock().unwrap().as_mut().unwrap().until = Instant::now();
        let (_, answer) = computer.meet(|stream| connect(stream, &offer.id, &offer.key).err());
        assert_eq!(answer, Some(NOT_PAIRED));

        // A phone can't use the code for anything but pairing.
        computer.offer(b"0123456789");
        let (happened, _) = computer.meet(|stream| {
            let phone = Mutex::new(Store::new(TempDb::new("net-stranger").open()).unwrap());
            sync(&phone, stream, &offer.id, &offer.key)
        });
        assert!(happened.is_err());
    }

    #[test]
    fn codes_for_pairing() {
        let code = pairing_code(Ipv4Addr::new(192, 168, 1, 20), 47113, b"0123456789");
        // The Android app has the same one in a test.
        assert_eq!(code, "R2M0255R14R32CHK6GTKCDSR74G0");
        assert_eq!(base32(&[0xff; 5]), "ZZZZZZZZ");
        let (path, size) = qr(&format!("LMCHAT:{code}/10.0.0.5")).unwrap();
        assert!(size >= 25 && path.starts_with("M0 0h1v1h-1z"));
        assert!(is_near("192.168.1.20".parse().unwrap()) && is_near("127.0.0.1".parse().unwrap()));
        assert!(!is_near("8.8.8.8".parse().unwrap()) && !is_near("2001:db8::1".parse().unwrap()));
        assert!(own_addresses().iter().all(|a| a.is_private()));
    }

    /// Plays the computer for an Android app on this PC, for example on a virtual phone:
    /// cargo test serve_for_a_phone -- --ignored --nocapture
    #[test]
    #[ignore = "waits for a phone"]
    fn serve_for_a_phone() {
        let tmp = TempDb::new("net-real");
        let computer = Computer::new(&tmp);
        {
            let store = computer.state.lock().unwrap();
            store.db.set_setting(SYNC_KEYS, "1").unwrap();
            let server = store.db.add_provider("LM Studio", "http://localhost:1234/v1", &store.enc_key("sk-computer").unwrap(), "lm-studio").unwrap();
            let chat = store.db.add_conversation("From the computer", "Be brief.", "chat").unwrap();
            store.db.patch_conversation(chat, None, None, Some(server), Some("small"), None, None).unwrap();
            store.db.add_message(chat, "user", "Hello from the computer").unwrap();
            store.db.add_reply(chat, "**Hi!**", Some(3), Some(21.5), None, None).unwrap();
        }
        computer.offer(b"0123456789");
        // This is how a virtual phone sees the PC it runs on.
        let port = computer.listener.local_addr().unwrap().port();
        println!("code: {}", pairing_code(Ipv4Addr::new(10, 0, 2, 2), port, b"0123456789"));
        for stream in computer.listener.incoming() {
            println!("{:?}", serve(&computer.state, &computer.offer, stream.unwrap(), |_| {}));
        }
    }
}
