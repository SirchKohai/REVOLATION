//! Câble link Game Boy entre deux PC, avec un simple code à 4 chiffres.
//!
//! Le cœur Gambatte parle un protocole série bloquant : quand la console « maître » envoie un
//! octet, `retro_run` attend la réponse de l'autre console. Brancher ce flux directement sur
//! Internet gelait donc toute la fenêtre dès que l'ami n'était pas prêt. Ici, un proxy local
//! comprend ce protocole et garantit une réponse au cœur en temps borné :
//!   Q (maître) -> R (l'esclave a répondu) | N (pas prêt : câble vide, 0xFF).
//!
//! Transport : réseau local d'abord (découverte UDP), sinon relais publics MQTT. Seuls des octets
//! série et un identifiant de session aléatoire circulent : ni pseudo, ni nom de machine.

use rand::Rng;
use std::io::{Error, ErrorKind, Read, Result as IoResult, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const ONLINE_RELAYS: &[(&str, u16)] = &[
    ("broker.emqx.io", 1883),
    ("broker.hivemq.com", 1883),
    ("test.mosquitto.org", 1883),
];
const LAN_PORT: u16 = 56421;

/// Durée maximale pendant laquelle le cœur attend l'autre console.
const REQUEST_TIMEOUT: Duration = Duration::from_millis(2500);
/// Attente accordée à une console qui était prête il y a un instant.
const HOLD_ACTIVE: Duration = Duration::from_millis(400);
/// Attente accordée à une console qui n'écoute pas le port série.
const HOLD_IDLE: Duration = Duration::from_millis(60);
const PEER_LOST: Duration = Duration::from_secs(12);

/// Nombre d'images consécutives où la console locale attend un octet (mis à jour par le cœur).
pub static SERIAL_READY_FRAMES: AtomicU32 = AtomicU32::new(0);
/// Demande de libérer immédiatement le cœur (fermeture du jeu).
pub static CORE_ABORT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Idle,
    Hosting,
    Joining,
    Connected,
}

#[derive(Clone, Debug)]
pub struct LinkSnapshot {
    pub state: LinkState,
    pub code: String,
    /// « Réseau local » ou « Internet »
    pub route: String,
    /// Le jeu est branché sur le câble
    pub game_plugged: bool,
    pub bytes_exchanged: u64,
    pub rtt_ms: f32,
    pub message: String,
}

type Shared = Arc<Mutex<LinkSnapshot>>;

pub struct LinkCableManager {
    shared: Shared,
    stop: Arc<AtomicBool>,
    port: u16,
}

fn snapshot_with(state: LinkState, code: &str, message: &str) -> Shared {
    Arc::new(Mutex::new(LinkSnapshot {
        state,
        code: code.to_string(),
        route: String::new(),
        game_plugged: false,
        bytes_exchanged: 0,
        rtt_ms: 0.0,
        message: message.to_string(),
    }))
}

impl LinkCableManager {
    pub fn new() -> Self {
        Self {
            shared: snapshot_with(LinkState::Idle, "", ""),
            stop: Arc::new(AtomicBool::new(false)),
            port: 0,
        }
    }

    pub fn snapshot(&self) -> LinkSnapshot {
        lock(&self.shared).clone()
    }

    /// Port local sur lequel Gambatte doit se brancher, si le câble est connecté.
    pub fn gambatte_port(&self) -> Option<u16> {
        (lock(&self.shared).state == LinkState::Connected).then_some(self.port)
    }

    fn begin(&mut self, state: LinkState, code: &str, message: &str) -> Option<TcpListener> {
        self.disconnect();
        self.stop = Arc::new(AtomicBool::new(false));
        self.shared = snapshot_with(state, code, message);
        // Le port local du cœur est réservé dès maintenant : il sera prêt avant la connexion.
        match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
            Ok(l) => {
                self.port = l.local_addr().map(|a| a.port()).unwrap_or(0);
                Some(l)
            }
            Err(e) => {
                fail(&self.shared, format!("Port local indisponible : {}", e));
                None
            }
        }
    }

    pub fn create_link(&mut self) -> String {
        let code = format!("{:04}", rand::thread_rng().gen_range(0..10_000));
        let Some(core) = self.begin(LinkState::Hosting, &code, "Ouverture du lobby...") else {
            return code;
        };
        let (shared, stop, c) = (Arc::clone(&self.shared), Arc::clone(&self.stop), code.clone());
        thread::spawn(move || {
            let (tx, rx) = mpsc::channel::<Transport>();
            let taken = Arc::new(AtomicBool::new(false));
            let online = Arc::new(AtomicU32::new(0));
            {
                let (tx, stop, taken, c) = (tx.clone(), Arc::clone(&stop), Arc::clone(&taken), c.clone());
                thread::spawn(move || host_lan(&c, &stop, &taken, tx));
            }
            for &relay in ONLINE_RELAYS {
                let (tx, stop, taken, c, online) =
                    (tx.clone(), Arc::clone(&stop), Arc::clone(&taken), c.clone(), Arc::clone(&online));
                thread::spawn(move || host_relay(relay, &c, &stop, &taken, &online, tx));
            }
            drop(tx);
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(t) => return run_session(&shared, &stop, t, core),
                    Err(RecvTimeoutError::Disconnected) => {
                        return fail(&shared, "Connexion interrompue. Recrée un lobby.".into());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                lock(&shared).message = if online.load(Ordering::Relaxed) > 0 {
                    "En attente de ton ami...".into()
                } else {
                    "Connexion en ligne en cours...".into()
                };
            }
        });
        code
    }

    pub fn join_link(&mut self, code: &str) {
        let code: String = code.chars().filter(|c| c.is_ascii_digit()).take(4).collect();
        if code.len() != 4 {
            lock(&self.shared).message = "Entre exactement 4 chiffres.".into();
            return;
        }
        let Some(core) = self.begin(LinkState::Joining, &code, "Recherche du lobby...") else { return };
        let (shared, stop) = (Arc::clone(&self.shared), Arc::clone(&self.stop));
        thread::spawn(move || {
            // LINK_ONLINE_ONLY : utilisé par les tests pour forcer le passage par Internet.
            if std::env::var_os("LINK_ONLINE_ONLY").is_none() {
                if let Some(t) = join_lan(&code, &stop) {
                    return run_session(&shared, &stop, t, core);
                }
            }
            let sid = format!("{:016x}", rand::thread_rng().gen::<u64>());
            let (tx, rx) = mpsc::channel::<Transport>();
            let found = Arc::new(AtomicBool::new(false));
            for &relay in ONLINE_RELAYS {
                let (tx, stop, found, c, sid) =
                    (tx.clone(), Arc::clone(&stop), Arc::clone(&found), code.clone(), sid.clone());
                thread::spawn(move || join_relay(relay, &c, &sid, &stop, &found, tx));
            }
            drop(tx);
            match rx.recv() {
                Ok(t) => run_session(&shared, &stop, t, core),
                Err(_) if stop.load(Ordering::Relaxed) => {}
                Err(_) => fail(&shared, format!("Aucun lobby trouvé avec le code {}.", code)),
            }
        });
    }

    pub fn disconnect(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut g = lock(&self.shared);
        g.state = LinkState::Idle;
        g.game_plugged = false;
        g.code.clear();
        g.message.clear();
    }
}

impl Drop for LinkCableManager {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn lock(s: &Shared) -> std::sync::MutexGuard<'_, LinkSnapshot> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

fn fail(shared: &Shared, message: String) {
    let mut g = lock(shared);
    g.state = LinkState::Idle;
    g.game_plugged = false;
    g.message = message;
}

// ---------------------------------------------------------------------------
// Transport : trames courtes sur TCP direct (réseau local) ou sur MQTT (Internet)
// ---------------------------------------------------------------------------

enum Wire {
    Direct,
    Mqtt { topic_out: String, topic_in: String },
}

struct Transport {
    stream: TcpStream,
    wire: Wire,
    buf: Vec<u8>,
}

impl Transport {
    fn new(stream: TcpStream, wire: Wire) -> Self {
        Self { stream, wire, buf: Vec::new() }
    }

    fn encode(wire: &Wire, payload: &[u8]) -> Vec<u8> {
        match wire {
            Wire::Direct => {
                let mut p = vec![payload.len() as u8];
                p.extend_from_slice(payload);
                p
            }
            Wire::Mqtt { topic_out, .. } => mqtt_publish_packet(topic_out, payload),
        }
    }

    /// Lit la prochaine trame ; `Ok(None)` si rien n'est arrivé pendant le délai de lecture.
    /// Le tampon conserve les trames incomplètes : une lecture partielle ne désynchronise rien.
    fn read(&mut self) -> IoResult<Option<Vec<u8>>> {
        loop {
            match &self.wire {
                Wire::Direct => {
                    if let Some(&n) = self.buf.first() {
                        let n = n as usize;
                        if self.buf.len() > n {
                            let frame = self.buf[1..=n].to_vec();
                            self.buf.drain(..=n);
                            return Ok(Some(frame));
                        }
                    }
                }
                Wire::Mqtt { topic_in, .. } => {
                    while let Some((kind, body)) = mqtt_take_packet(&mut self.buf)? {
                        if let Some((topic, payload)) = mqtt_publish_parts(kind, &body) {
                            if topic == *topic_in {
                                return Ok(Some(payload));
                            }
                        }
                    }
                }
            }
            if !fill(&mut self.stream, &mut self.buf)? {
                return Ok(None);
            }
        }
    }
}

fn fill(stream: &mut TcpStream, buf: &mut Vec<u8>) -> IoResult<bool> {
    let mut tmp = [0u8; 2048];
    match stream.read(&mut tmp) {
        Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
        Ok(n) => {
            buf.extend_from_slice(&tmp[..n]);
            Ok(true)
        }
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(false),
        Err(e) => Err(e),
    }
}

fn tune(stream: &TcpStream) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
}

// ---- Réseau local ----

fn host_lan(code: &str, stop: &AtomicBool, taken: &AtomicBool, tx: Sender<Transport>) {
    let Ok(udp) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, LAN_PORT)) else { return };
    let Ok(tcp) = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return };
    let Ok(port) = tcp.local_addr().map(|a| a.port()) else { return };
    let _ = udp.set_read_timeout(Some(Duration::from_millis(60)));
    let _ = tcp.set_nonblocking(true);
    let ask = format!("REVOLATION3?{}", code);
    let answer = format!("REVOLATION3!{}:{}", code, port);
    let hello = format!("H{}", code);
    let mut buf = [0u8; 64];
    while !stop.load(Ordering::Relaxed) && !taken.load(Ordering::Relaxed) {
        if let Ok((n, from)) = udp.recv_from(&mut buf) {
            if &buf[..n] == ask.as_bytes() {
                let _ = udp.send_to(answer.as_bytes(), from);
            }
        }
        let Ok((stream, _)) = tcp.accept() else { continue };
        let _ = stream.set_nonblocking(false);
        tune(&stream);
        let mut t = Transport::new(stream, Wire::Direct);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(2) {
            match t.read() {
                // Seul un joueur qui connaît le code est accepté.
                Ok(Some(f)) if f == hello.as_bytes() => {
                    if !taken.swap(true, Ordering::SeqCst)
                        && t.stream.write_all(&Transport::encode(&Wire::Direct, b"W")).is_ok()
                    {
                        let _ = tx.send(t);
                    }
                    return;
                }
                Ok(None) => {}
                _ => break,
            }
        }
    }
}

fn join_lan(code: &str, stop: &AtomicBool) -> Option<Transport> {
    let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    let _ = udp.set_broadcast(true);
    let _ = udp.set_read_timeout(Some(Duration::from_millis(150)));
    let ask = format!("REVOLATION3?{}", code);
    let prefix = format!("REVOLATION3!{}:", code);
    let mut buf = [0u8; 64];
    for _ in 0..6 {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        for ip in [Ipv4Addr::LOCALHOST, Ipv4Addr::BROADCAST] {
            let _ = udp.send_to(ask.as_bytes(), (ip, LAN_PORT));
        }
        let Ok((n, from)) = udp.recv_from(&mut buf) else {
            // Windows signale aussitôt un port fermé : garder malgré tout un vrai délai.
            thread::sleep(Duration::from_millis(60));
            continue;
        };
        let Some(port) = std::str::from_utf8(&buf[..n])
            .ok()
            .and_then(|s| s.strip_prefix(prefix.as_str()))
            .and_then(|p| p.parse::<u16>().ok())
        else {
            continue;
        };
        let Ok(stream) = TcpStream::connect_timeout(&SocketAddr::new(from.ip(), port), Duration::from_secs(2)) else {
            continue;
        };
        tune(&stream);
        let mut t = Transport::new(stream, Wire::Direct);
        let hello = Transport::encode(&Wire::Direct, format!("H{}", code).as_bytes());
        if t.stream.write_all(&hello).is_err() {
            continue;
        }
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(2) {
            match t.read() {
                Ok(Some(f)) if f == b"W" => return Some(t),
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    None
}

// ---- Internet (relais MQTT publics, aucun port à ouvrir) ----

fn topic(code: &str, tail: &str) -> String {
    format!("revolation/v3/{}/{}", code, tail)
}

fn host_relay(
    relay: (&str, u16),
    code: &str,
    stop: &AtomicBool,
    taken: &AtomicBool,
    online: &AtomicU32,
    tx: Sender<Transport>,
) {
    let done = || stop.load(Ordering::Relaxed) || taken.load(Ordering::Relaxed);
    while !done() {
        let Ok(stream) = mqtt_connect(relay) else {
            for _ in 0..50 {
                if done() {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
            continue;
        };
        let hello = topic(code, "hello");
        let mut t = Transport::new(stream, Wire::Mqtt { topic_out: String::new(), topic_in: hello.clone() });
        if t.stream.write_all(&mqtt_subscribe_packet(&hello)).is_err() {
            continue;
        }
        online.fetch_add(1, Ordering::Relaxed);
        let mut last_ping = Instant::now();
        while !done() {
            if last_ping.elapsed() > Duration::from_secs(15) {
                last_ping = Instant::now();
                if t.stream.write_all(&[0xC0, 0x00]).is_err() {
                    break;
                }
            }
            let sid = match t.read() {
                Ok(Some(p)) => String::from_utf8_lossy(&p).to_string(),
                Ok(None) => continue,
                Err(_) => break,
            };
            if sid.len() != 16 || !sid.bytes().all(|b| b.is_ascii_hexdigit()) {
                continue;
            }
            if taken.swap(true, Ordering::SeqCst) {
                return;
            }
            let c2h = topic(code, &format!("{}/c2h", sid));
            t.wire = Wire::Mqtt { topic_out: topic(code, &format!("{}/h2c", sid)), topic_in: c2h.clone() };
            if t.stream.write_all(&mqtt_subscribe_packet(&c2h)).is_ok()
                && t.stream.write_all(&Transport::encode(&t.wire, b"W")).is_ok()
            {
                let _ = tx.send(t);
                return;
            }
            taken.store(false, Ordering::SeqCst);
            break;
        }
        online.fetch_sub(1, Ordering::Relaxed);
    }
}

fn join_relay(
    relay: (&str, u16),
    code: &str,
    sid: &str,
    stop: &AtomicBool,
    found: &AtomicBool,
    tx: Sender<Transport>,
) {
    let Ok(stream) = mqtt_connect(relay) else { return };
    let h2c = topic(code, &format!("{}/h2c", sid));
    let wire = Wire::Mqtt { topic_out: topic(code, &format!("{}/c2h", sid)), topic_in: h2c.clone() };
    let mut t = Transport::new(stream, wire);
    if t.stream.write_all(&mqtt_subscribe_packet(&h2c)).is_err() {
        return;
    }
    let hello = mqtt_publish_packet(&topic(code, "hello"), sid.as_bytes());
    for _ in 0..8 {
        if t.stream.write_all(&hello).is_err() {
            return;
        }
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(1500) {
            if stop.load(Ordering::Relaxed) || found.load(Ordering::Relaxed) {
                return;
            }
            match t.read() {
                Ok(Some(f)) if f == b"W" => {
                    if !found.swap(true, Ordering::SeqCst) {
                        let _ = tx.send(t);
                    }
                    return;
                }
                Ok(_) => {}
                Err(_) => return,
            }
        }
    }
}

fn mqtt_connect((host, port): (&str, u16)) -> IoResult<TcpStream> {
    let mut last = Error::new(ErrorKind::NotFound, "DNS vide");
    for addr in (host, port).to_socket_addrs()? {
        let mut s = match TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
            Ok(s) => s,
            Err(e) => {
                last = e;
                continue;
            }
        };
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let mut body = vec![0, 4, b'M', b'Q', b'T', b'T', 4, 2, 0, 45];
        push_str(&mut body, &format!("rev{:016x}", rand::thread_rng().gen::<u64>()));
        s.write_all(&packet(0x10, &body))?;
        let mut ack = [0u8; 4];
        s.read_exact(&mut ack)?;
        if ack[0] != 0x20 || ack[3] != 0 {
            return Err(Error::new(ErrorKind::ConnectionRefused, "relais refusé"));
        }
        tune(&s);
        return Ok(s);
    }
    Err(last)
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    let mut n = body.len();
    loop {
        let b = (n % 128) as u8;
        n /= 128;
        out.push(if n > 0 { b | 0x80 } else { b });
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(body);
    out
}

fn mqtt_subscribe_packet(topic: &str) -> Vec<u8> {
    let mut body = vec![0, 1];
    push_str(&mut body, topic);
    body.push(0);
    packet(0x82, &body)
}

fn mqtt_publish_packet(topic: &str, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    push_str(&mut body, topic);
    body.extend_from_slice(payload);
    packet(0x30, &body)
}

/// Retire un paquet complet du tampon, ou `None` s'il manque encore des octets.
fn mqtt_take_packet(buf: &mut Vec<u8>) -> IoResult<Option<(u8, Vec<u8>)>> {
    if buf.is_empty() {
        return Ok(None);
    }
    let (mut len, mut shift, mut i) = (0usize, 0u32, 1usize);
    loop {
        let Some(&b) = buf.get(i) else { return Ok(None) };
        len |= ((b & 0x7F) as usize) << shift;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift > 21 {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    if len > 65_536 {
        return Err(ErrorKind::InvalidData.into());
    }
    if buf.len() < i + len {
        return Ok(None);
    }
    let (kind, body) = (buf[0], buf[i..i + len].to_vec());
    buf.drain(..i + len);
    Ok(Some((kind, body)))
}

fn mqtt_publish_parts(kind: u8, body: &[u8]) -> Option<(String, Vec<u8>)> {
    if kind >> 4 != 3 || body.len() < 2 {
        return None;
    }
    let mut at = 2 + u16::from_be_bytes([body[0], body[1]]) as usize;
    let topic = String::from_utf8_lossy(body.get(2..at)?).to_string();
    if (kind >> 1) & 3 > 0 {
        at += 2;
    }
    Some((topic, body.get(at..)?.to_vec()))
}

// ---------------------------------------------------------------------------
// Session : arbitre les échanges entre le cœur local et la console distante
// ---------------------------------------------------------------------------

enum Event {
    CoreOpen(TcpStream),
    CoreClosed,
    Core([u8; 2]),
    Net(Vec<u8>),
    NetLost,
}

fn run_session(shared: &Shared, stop: &Arc<AtomicBool>, mut t: Transport, core_port: TcpListener) {
    let Ok(mut out) = t.stream.try_clone() else {
        return fail(shared, "Connexion interrompue.".into());
    };
    let (direct, wire) = match &t.wire {
        Wire::Direct => (true, Wire::Direct),
        Wire::Mqtt { topic_out, .. } => {
            (false, Wire::Mqtt { topic_out: topic_out.clone(), topic_in: String::new() })
        }
    };
    let alive = Arc::new(AtomicBool::new(true));
    let (tx, rx) = mpsc::channel::<Event>();
    {
        let (tx, alive) = (tx.clone(), Arc::clone(&alive));
        thread::spawn(move || {
            while alive.load(Ordering::Relaxed) {
                match t.read() {
                    Ok(Some(f)) => {
                        let _ = tx.send(Event::Net(f));
                    }
                    Ok(None) => {}
                    Err(_) => {
                        let _ = tx.send(Event::NetLost);
                        break;
                    }
                }
            }
        });
    }
    {
        let alive = Arc::clone(&alive);
        thread::spawn(move || core_loop(core_port, &alive, tx));
    }
    {
        let mut g = lock(shared);
        if stop.load(Ordering::Relaxed) {
            alive.store(false, Ordering::Relaxed);
            return;
        }
        g.state = LinkState::Connected;
        g.route = if direct { "Réseau local".into() } else { "Internet".into() };
        g.message.clear();
    }

    let mut send = |p: &[u8]| out.write_all(&Transport::encode(&wire, p)).is_ok();
    let end = session_loop(shared, stop, &rx, &mut send, direct);
    send(b"B");
    alive.store(false, Ordering::Relaxed);
    if !direct {
        let _ = out.write_all(&[0xE0, 0x00]);
    }
    thread::sleep(Duration::from_millis(50));
    let _ = out.shutdown(std::net::Shutdown::Both);
    if let Some(msg) = end {
        fail(shared, msg.into());
    }
}

/// Accepte les branchements successifs du cœur (un par lancement de jeu) et lit ses paires d'octets.
fn core_loop(listener: TcpListener, alive: &AtomicBool, tx: Sender<Event>) {
    let _ = listener.set_nonblocking(true);
    while alive.load(Ordering::Relaxed) {
        let Ok((mut sock, _)) = listener.accept() else {
            thread::sleep(Duration::from_millis(20));
            continue;
        };
        let _ = sock.set_nonblocking(false);
        tune(&sock);
        let Ok(writer) = sock.try_clone() else { continue };
        if tx.send(Event::CoreOpen(writer)).is_err() {
            return;
        }
        let mut buf = Vec::new();
        while alive.load(Ordering::Relaxed) {
            match fill(&mut sock, &mut buf) {
                Ok(true) => {
                    while buf.len() >= 2 {
                        let _ = tx.send(Event::Core([buf[0], buf[1]]));
                        buf.drain(..2);
                    }
                }
                Ok(false) => {}
                Err(_) => break,
            }
        }
        let _ = tx.send(Event::CoreClosed);
    }
}

struct Incoming {
    seq: u16,
    data: [u8; 2],
    at: Instant,
}

/// Octets vus par une console maître quand personne ne répond au bout du câble.
const NOBODY: [u8; 2] = [0xFF, 0];

fn answer_core(core: &mut Option<TcpStream>, data: [u8; 2]) {
    if let Some(c) = core.as_mut() {
        let _ = c.write_all(&data);
    }
}

/// Renvoie le message de fin, ou `None` si c'est le joueur local qui a débranché.
fn session_loop(
    shared: &Shared,
    stop: &AtomicBool,
    rx: &Receiver<Event>,
    send: &mut dyn FnMut(&[u8]) -> bool,
    direct: bool,
) -> Option<&'static str> {
    const LOST: Option<&str> = Some("Connexion perdue avec ton ami.");
    let start = Instant::now();
    let mut core: Option<TcpStream> = None;
    let mut seq: u16 = 0;
    let mut asked: Option<(u16, Instant)> = None; // notre cœur attend une réponse
    let mut held: Option<Incoming> = None; // octet distant pas encore remis au cœur
    let mut given: Option<u16> = None; // octet remis au cœur, réponse attendue
    let mut last_answer: Option<Instant> = None;
    let mut last_rx = Instant::now();
    let mut next_ping = Instant::now();

    let frame = |kind: u8, seq: u16, d: [u8; 2]| {
        let s = seq.to_be_bytes();
        [kind, s[0], s[1], d[0], d[1]]
    };

    loop {
        if stop.load(Ordering::Relaxed) {
            if asked.is_some() {
                answer_core(&mut core, NOBODY);
            }
            return None;
        }
        let mut exchanged = false;
        match rx.recv_timeout(Duration::from_millis(3)) {
            Ok(Event::CoreOpen(s)) => {
                core = Some(s);
                (asked, given) = (None, None);
                lock(shared).game_plugged = true;
            }
            Ok(Event::CoreClosed) => {
                core = None;
                (asked, given) = (None, None);
                lock(shared).game_plugged = false;
            }
            Ok(Event::Core(d)) => {
                if let Some(s) = given.take() {
                    // Bit 7 = vraie réponse d'esclave. Sinon le jeu est passé maître entre-temps.
                    let kind = if d[1] & 0x80 != 0 { b'R' } else { b'N' };
                    if !send(&frame(kind, s, d)) {
                        return LOST;
                    }
                    last_answer = Some(Instant::now());
                } else if d[1] & 0x80 == 0 {
                    if let Some(h) = held.take() {
                        if !send(&frame(b'N', h.seq, NOBODY)) {
                            return LOST;
                        }
                    }
                    seq = seq.wrapping_add(1);
                    asked = Some((seq, Instant::now()));
                    if !send(&frame(b'Q', seq, d)) {
                        return LOST;
                    }
                }
                exchanged = true;
            }
            Ok(Event::Net(f)) => {
                last_rx = Instant::now();
                match f.as_slice() {
                    [b'Q', a, b, d0, d1] => {
                        if asked.take().is_some() {
                            // Deux maîtres en même temps : personne n'est servi, le jeu réessaie.
                            answer_core(&mut core, NOBODY);
                        } else {
                            let seq = u16::from_be_bytes([*a, *b]);
                            held = Some(Incoming { seq, data: [*d0, *d1], at: Instant::now() });
                        }
                    }
                    [k @ (b'R' | b'N'), a, b, d0, d1] => {
                        if asked.map(|(s, _)| s) == Some(u16::from_be_bytes([*a, *b])) {
                            asked = None;
                            answer_core(&mut core, if *k == b'R' { [*d0, *d1] } else { NOBODY });
                            exchanged = true;
                        }
                    }
                    [b'P', a, b, c, d] => {
                        if !send(&[b'O', *a, *b, *c, *d]) {
                            return LOST;
                        }
                    }
                    [b'O', a, b, c, d] => {
                        let sent = u32::from_be_bytes([*a, *b, *c, *d]);
                        let rtt = (start.elapsed().as_millis() as u32).wrapping_sub(sent) as f32;
                        let mut g = lock(shared);
                        g.rtt_ms = if g.rtt_ms == 0.0 { rtt } else { g.rtt_ms * 0.7 + rtt * 0.3 };
                    }
                    [b'B'] => {
                        if asked.is_some() {
                            answer_core(&mut core, NOBODY);
                        }
                        return Some("Ton ami a débranché le câble.");
                    }
                    _ => {}
                }
            }
            Ok(Event::NetLost) | Err(RecvTimeoutError::Disconnected) => return LOST,
            Err(RecvTimeoutError::Timeout) => {}
        }

        // Remettre l'octet distant au jeu seulement s'il l'attend réellement.
        if let Some(h) = &held {
            let ready = SERIAL_READY_FRAMES.load(Ordering::Relaxed);
            let chaining = last_answer.is_some_and(|t| t.elapsed() < Duration::from_millis(150));
            let limit = if ready > 0 || chaining { HOLD_ACTIVE } else { HOLD_IDLE };
            if core.is_some() && given.is_none() && (chaining || ready >= 2) {
                given = Some(h.seq);
                answer_core(&mut core, h.data);
                held = None;
            } else if core.is_none() || h.at.elapsed() > limit {
                if !send(&frame(b'N', h.seq, NOBODY)) {
                    return LOST;
                }
                held = None;
            }
        }
        // Ne jamais laisser le cœur bloqué.
        if let Some((_, at)) = asked {
            if at.elapsed() > REQUEST_TIMEOUT || CORE_ABORT.load(Ordering::Relaxed) {
                asked = None;
                answer_core(&mut core, NOBODY);
            }
        }
        if exchanged {
            lock(shared).bytes_exchanged += 1;
        }
        if Instant::now() >= next_ping {
            next_ping = Instant::now() + Duration::from_millis(if direct { 1000 } else { 2000 });
            let ts = (start.elapsed().as_millis() as u32).to_be_bytes();
            if !send(&[b'P', ts[0], ts[1], ts[2], ts[3]]) {
                return LOST;
            }
        }
        if last_rx.elapsed() > PEER_LOST {
            return LOST;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::libretro::{configure_gambatte_link, LibretroCore};
    use std::path::PathBuf;

    #[test]
    fn mqtt_partial_packets() {
        let whole = mqtt_publish_packet("a/b", &[7; 200]);
        let mut buf = Vec::new();
        for (i, b) in whole.iter().enumerate() {
            buf.push(*b);
            let got = mqtt_take_packet(&mut buf).unwrap();
            assert_eq!(got.is_some(), i + 1 == whole.len());
            if let Some((k, body)) = got {
                assert_eq!(mqtt_publish_parts(k, &body).unwrap(), ("a/b".to_string(), vec![7; 200]));
            }
        }
    }

    /// Un processus = une console. Lancé deux fois par tools/test_link.py avec des ROM de test.
    #[test]
    #[ignore]
    fn link_process() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let dll = PathBuf::from(env("LINK_DLL"));
        let mut core = LibretroCore::load_for_console(&dll, &PathBuf::from(env("LINK_ROM")), "gb", &[]).unwrap();
        let mut mgr = LinkCableManager::new();
        if env("LINK_ROLE") == "host" {
            println!("CODE {}", mgr.create_link());
        } else {
            mgr.join_link(&env("LINK_CODE"));
        }
        let t0 = Instant::now();
        let secs: u64 = env("LINK_SECS").parse().unwrap_or(30);
        let (mut plugged, mut worst, mut frames) = (false, 0f32, 0u32);
        while t0.elapsed().as_secs() < secs {
            if !plugged {
                if let Some(p) = mgr.gambatte_port() {
                    configure_gambatte_link(Some(p));
                    core.set_linked(true);
                    plugged = true;
                    println!("CONNECTE {:.1}s {}", t0.elapsed().as_secs_f32(), mgr.snapshot().route);
                }
            }
            let t = Instant::now();
            if core.step_frame(true, false).is_some() {
                frames += 1;
            }
            worst = worst.max(t.elapsed().as_secs_f32() * 1000.0);
            thread::sleep(Duration::from_millis(16).saturating_sub(t.elapsed()));
            if env("LINK_STAY").is_empty() && frames > 3 && core.peek_wram(0x1000) >= 0x80 {
                break;
            }
        }
        let s = mgr.snapshot();
        let n = core.peek_wram(0x1000);
        println!(
            "FIN n={} images={} {:.1}s pire_appel={:.0}ms rtt={:.0}ms etat={:?} {}",
            n, frames, t0.elapsed().as_secs_f32(), worst, s.rtt_ms, s.state, s.message
        );
        println!("RECU {:?}", (0..n as usize).map(|i| core.peek_wram(i)).collect::<Vec<u8>>());
        thread::sleep(Duration::from_millis(600)); // laisser l'autre console finir
        let t = Instant::now();
        drop(core);
        println!("FERMETURE {}ms", t.elapsed().as_millis());
    }
}
