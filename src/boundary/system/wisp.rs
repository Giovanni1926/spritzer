//! Server [Wisp](https://github.com/MercuryWorkshop/wisp-protocol) v1 locale: dà la rete alle
//! sandbox Linux (unkernel in WebView2). Nel browser il kernel non può aprire socket: il suo
//! stack di rete manda ogni connessione TCP o UDP del guest come flusso Wisp su un WebSocket, e
//! questo server la apre davvero con i socket di Windows.
//!
//! Ascolta solo su 127.0.0.1, su una porta scelta dal sistema, e accetta solo il percorso con
//! il gettone casuale di questa esecuzione dell'app. WebSocket (RFC 6455) scritto a mano: serve
//! solo l'handshake, i frame binari, ping/pong e close.
//!
//! Pacchetti Wisp: `[tipo u8][stream u32 LE][payload]`.
//! - CONNECT 0x01: `[tipo flusso u8: 1 TCP, 2 UDP][porta u16 LE][host]`
//! - DATA 0x02: byte del flusso (UDP: un datagramma)
//! - CONTINUE 0x03: `[buffer u32 LE]`, pacchetti che il client può ancora mandare
//! - CLOSE 0x04: `[motivo u8]`

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const CONNECT: u8 = 0x01;
const DATA: u8 = 0x02;
const CONTINUE: u8 = 0x03;
const CLOSE: u8 = 0x04;
const TCP: u8 = 0x01;
const UDP: u8 = 0x02;
/// Pacchetti DATA che il client può mandare per flusso prima di un CONTINUE.
const BUFFER: u32 = 128;
/// Motivi di CLOSE.
const REASON_VOLUNTARY: u8 = 0x02;
const REASON_UNREACHABLE: u8 = 0x42;
const REASON_REFUSED: u8 = 0x43;

static SERVER: OnceLock<Option<String>> = OnceLock::new();

/// URL `ws://127.0.0.1:<porta>/<gettone>` del server, avviato alla prima chiamata. `None` se
/// non si è potuto aprire il socket.
pub fn url() -> Option<String> {
    SERVER
        .get_or_init(|| {
            let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = listener.local_addr().ok()?.port();
            let token = token();
            let path = format!("/{token}");
            let p = path.clone();
            std::thread::Builder::new()
                .name("wisp".into())
                .spawn(move || {
                    for conn in listener.incoming().flatten() {
                        let p = p.clone();
                        let _ = std::thread::Builder::new().name("wisp-conn".into()).spawn(move || {
                            let _ = serve(conn, &p);
                        });
                    }
                })
                .ok()?;
            Some(format!("ws://127.0.0.1:{port}{path}"))
        })
        .clone()
}

/// Gettone casuale per il percorso (orologio, pid e indirizzo di uno stack mescolati con SHA-1).
fn token() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let local = 0u8;
    let seed = format!("{t}-{}-{:p}", std::process::id(), &local);
    sha1(seed.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

// ---------- WebSocket ----------

/// Lato server di un WebSocket: scrittura condivisa fra i thread dei flussi.
#[derive(Clone)]
struct Ws(Arc<Mutex<TcpStream>>);

impl Ws {
    fn send_binary(&self, payload: &[u8]) -> io::Result<()> {
        self.send(0x2, payload)
    }

    fn send(&self, opcode: u8, payload: &[u8]) -> io::Result<()> {
        let mut frame = Vec::with_capacity(payload.len() + 10);
        frame.push(0x80 | opcode);
        match payload.len() {
            n @ 0..=125 => frame.push(n as u8),
            n @ 126..=0xFFFF => {
                frame.push(126);
                frame.extend_from_slice(&(n as u16).to_be_bytes());
            }
            n => {
                frame.push(127);
                frame.extend_from_slice(&(n as u64).to_be_bytes());
            }
        }
        frame.extend_from_slice(payload);
        self.0.lock().unwrap_or_else(|e| e.into_inner()).write_all(&frame)
    }

    fn packet(&self, kind: u8, stream: u32, payload: &[u8]) -> io::Result<()> {
        let mut p = Vec::with_capacity(payload.len() + 5);
        p.push(kind);
        p.extend_from_slice(&stream.to_le_bytes());
        p.extend_from_slice(payload);
        self.send_binary(&p)
    }
}

/// Handshake HTTP → WebSocket. Restituisce false (e risponde 404) se il percorso è sbagliato.
fn handshake(reader: &mut BufReader<TcpStream>, path: &str) -> io::Result<bool> {
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let ok_path = line.split_whitespace().nth(1) == Some(path);
    let mut key = None;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((name, value)) = h.split_once(':')
            && name.trim().eq_ignore_ascii_case("sec-websocket-key")
        {
            key = Some(value.trim().to_string());
        }
    }
    let stream = reader.get_mut();
    let Some(key) = key.filter(|_| ok_path) else {
        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
        return Ok(false);
    };
    let accept = base64_encode(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(resp.as_bytes())?;
    Ok(true)
}

/// Legge un messaggio WebSocket completo (riunisce i frammenti). `None` alla chiusura.
fn read_message(r: &mut impl Read, ws: &Ws) -> io::Result<Option<Vec<u8>>> {
    let mut msg = Vec::new();
    loop {
        let mut h = [0u8; 2];
        r.read_exact(&mut h)?;
        let (fin, opcode, masked) = (h[0] & 0x80 != 0, h[0] & 0x0F, h[1] & 0x80 != 0);
        let len = match h[1] & 0x7F {
            126 => {
                let mut b = [0u8; 2];
                r.read_exact(&mut b)?;
                u16::from_be_bytes(b) as u64
            }
            127 => {
                let mut b = [0u8; 8];
                r.read_exact(&mut b)?;
                u64::from_be_bytes(b)
            }
            n => n as u64,
        };
        if len > 16 << 20 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "frame WebSocket troppo grande"));
        }
        let mut mask = [0u8; 4];
        if masked {
            r.read_exact(&mut mask)?;
        }
        let mut data = vec![0u8; len as usize];
        r.read_exact(&mut data)?;
        if masked {
            for (i, b) in data.iter_mut().enumerate() {
                *b ^= mask[i % 4];
            }
        }
        match opcode {
            0x8 => {
                let _ = ws.send(0x8, &[]);
                return Ok(None);
            }
            0x9 => {
                ws.send(0xA, &data)?;
                continue;
            }
            0xA => continue,
            _ => msg.extend_from_slice(&data),
        }
        if fin {
            return Ok(Some(msg));
        }
    }
}

// ---------- Wisp ----------

enum Flow {
    /// Connessione in apertura: i DATA arrivati nel frattempo, da scrivere appena è aperta.
    Pending(Vec<Vec<u8>>),
    Tcp(TcpStream),
    Udp(Arc<UdpSocket>),
}

struct Stream {
    flow: Flow,
    /// DATA ricevuti dall'ultimo CONTINUE.
    received: u32,
}

fn serve(conn: TcpStream, path: &str) -> io::Result<()> {
    conn.set_nodelay(true)?;
    let mut reader = BufReader::new(conn.try_clone()?);
    if !handshake(&mut reader, path)? {
        return Ok(());
    }
    let ws = Ws(Arc::new(Mutex::new(conn)));
    ws.packet(CONTINUE, 0, &BUFFER.to_le_bytes())?;
    let streams: Arc<Mutex<HashMap<u32, Stream>>> = Arc::default();
    let result = (|| -> io::Result<()> {
        while let Some(msg) = read_message(&mut reader, &ws)? {
            if msg.len() < 5 {
                continue;
            }
            let (kind, id, payload) = (msg[0], u32::from_le_bytes([msg[1], msg[2], msg[3], msg[4]]), &msg[5..]);
            match kind {
                CONNECT => connect(&ws, &streams, id, payload),
                DATA => data(&ws, &streams, id, payload),
                CLOSE => {
                    if let Some(s) = streams.lock().unwrap().remove(&id)
                        && let Flow::Tcp(t) = s.flow
                    {
                        let _ = t.shutdown(Shutdown::Both);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    })();
    for (_, s) in streams.lock().unwrap().drain() {
        if let Flow::Tcp(t) = s.flow {
            let _ = t.shutdown(Shutdown::Both);
        }
    }
    result
}

fn connect(ws: &Ws, streams: &Arc<Mutex<HashMap<u32, Stream>>>, id: u32, payload: &[u8]) {
    if payload.len() < 3 {
        return;
    }
    let (kind, port) = (payload[0], u16::from_le_bytes([payload[1], payload[2]]));
    let host = String::from_utf8_lossy(&payload[3..]).to_string();
    streams.lock().unwrap().insert(id, Stream { flow: Flow::Pending(Vec::new()), received: 0 });
    let (ws, streams) = (ws.clone(), streams.clone());
    // La connessione (DNS compreso) può richiedere tempo: su un thread a parte, così gli altri
    // flussi non aspettano.
    let _ = std::thread::Builder::new().name(format!("wisp-{id}")).spawn(move || {
        let opened = match kind {
            TCP => open_tcp(&host, port).map(Flow::Tcp),
            UDP => open_udp(&host, port).map(|u| Flow::Udp(Arc::new(u))),
            _ => Err(io::Error::new(io::ErrorKind::Unsupported, "tipo di flusso")),
        };
        let flow = match opened {
            Ok(f) => f,
            Err(e) => {
                streams.lock().unwrap().remove(&id);
                let reason = if e.kind() == io::ErrorKind::ConnectionRefused { REASON_REFUSED } else { REASON_UNREACHABLE };
                let _ = ws.packet(CLOSE, id, &[reason]);
                return;
            }
        };
        // Lettura dal socket: un clone per il thread, l'originale nella mappa per le scritture.
        enum Reader {
            Tcp(TcpStream),
            Udp(Arc<UdpSocket>),
        }
        let reader = match &flow {
            Flow::Tcp(t) => t.try_clone().map(Reader::Tcp),
            Flow::Udp(u) => Ok(Reader::Udp(u.clone())),
            Flow::Pending(_) => return,
        };
        let Ok(reader) = reader else { return };
        {
            let mut map = streams.lock().unwrap();
            // Chiuso dal client mentre si apriva.
            let Some(s) = map.get_mut(&id) else { return };
            let Flow::Pending(queued) = std::mem::replace(&mut s.flow, flow) else { return };
            for p in queued {
                let _ = match &s.flow {
                    Flow::Tcp(t) => (&*t).write_all(&p),
                    Flow::Udp(u) => u.send(&p).map(|_| ()),
                    Flow::Pending(_) => Ok(()),
                };
            }
        }
        let mut buf = vec![0u8; 64 << 10];
        match reader {
            Reader::Tcp(mut r) => {
                loop {
                    match r.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if ws.packet(DATA, id, &buf[..n]).is_err() {
                                break;
                            }
                        }
                    }
                }
                if streams.lock().unwrap().remove(&id).is_some() {
                    let _ = ws.packet(CLOSE, id, &[REASON_VOLUNTARY]);
                }
            }
            Reader::Udp(u) => {
                let _ = u.set_read_timeout(Some(Duration::from_secs(1)));
                while streams.lock().unwrap().contains_key(&id) {
                    match u.recv(&mut buf) {
                        Ok(n) => {
                            if ws.packet(DATA, id, &buf[..n]).is_err() {
                                break;
                            }
                        }
                        Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                        Err(_) => break,
                    }
                }
            }
        }
    });
}

fn data(ws: &Ws, streams: &Arc<Mutex<HashMap<u32, Stream>>>, id: u32, payload: &[u8]) {
    let mut map = streams.lock().unwrap();
    let Some(s) = map.get_mut(&id) else { return };
    let ok = match &mut s.flow {
        Flow::Pending(q) => {
            q.push(payload.to_vec());
            true
        }
        Flow::Tcp(t) => (&*t).write_all(payload).is_ok(),
        Flow::Udp(u) => u.send(payload).is_ok(),
    };
    s.received += 1;
    let replenish = s.received >= BUFFER / 2;
    if replenish {
        s.received = 0;
    }
    if !ok {
        map.remove(&id);
        drop(map);
        let _ = ws.packet(CLOSE, id, &[REASON_UNREACHABLE]);
        return;
    }
    drop(map);
    if replenish {
        let _ = ws.packet(CONTINUE, id, &BUFFER.to_le_bytes());
    }
}

fn open_tcp(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut last = io::Error::new(io::ErrorKind::NotFound, "indirizzo non trovato");
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, Duration::from_secs(10)) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn open_udp(host: &str, port: u16) -> io::Result<UdpSocket> {
    let addr = (host, port).to_socket_addrs()?.find(|a| a.is_ipv4()).ok_or(io::ErrorKind::NotFound)?;
    let sock = UdpSocket::bind(("0.0.0.0", 0))?;
    sock.connect(addr)?;
    Ok(sock)
}

// ---------- SHA-1 e base64 (solo per l'handshake) ----------

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_accept_matches_rfc_example() {
        // RFC 6455 §1.3.
        let k = "dGhlIHNhbXBsZSBub25jZQ==";
        let accept = base64_encode(&sha1(format!("{k}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert_eq!(sha1(b"abc").iter().map(|b| format!("{b:02x}")).collect::<String>(), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn tcp_stream_round_trip() {
        // Server di eco locale, client WebSocket minimale che apre un flusso TCP verso di esso.
        let echo = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let echo_port = echo.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = echo.accept().unwrap();
            let mut b = [0u8; 5];
            s.read_exact(&mut b).unwrap();
            s.write_all(&b).unwrap();
        });
        let url = url().unwrap();
        let rest = url.strip_prefix("ws://").unwrap();
        let (addr, path) = rest.split_at(rest.find('/').unwrap());
        let mut c = TcpStream::connect(addr).unwrap();
        write!(c, "GET {path} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
        let mut r = BufReader::new(c.try_clone().unwrap());
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.contains("101"), "{line}");
        while line != "\r\n" {
            line.clear();
            r.read_line(&mut line).unwrap();
        }
        let send = |c: &mut TcpStream, p: &[u8]| {
            let mut f = vec![0x82, 0x80 | p.len() as u8, 1, 2, 3, 4];
            f.extend(p.iter().enumerate().map(|(i, b)| b ^ [1, 2, 3, 4][i % 4]));
            c.write_all(&f).unwrap();
        };
        let recv = |r: &mut BufReader<TcpStream>| {
            let mut h = [0u8; 2];
            r.read_exact(&mut h).unwrap();
            let mut d = vec![0u8; (h[1] & 0x7F) as usize];
            r.read_exact(&mut d).unwrap();
            d
        };
        assert_eq!(recv(&mut r)[0], CONTINUE);
        let mut p = vec![CONNECT, 7, 0, 0, 0, TCP];
        p.extend_from_slice(&echo_port.to_le_bytes());
        p.extend_from_slice(b"127.0.0.1");
        send(&mut c, &p);
        send(&mut c, &[DATA, 7, 0, 0, 0, b'h', b'e', b'l', b'l', b'o']);
        let got = recv(&mut r);
        assert_eq!((got[0], &got[1..5], &got[5..]), (DATA, &[7u8, 0, 0, 0][..], &b"hello"[..]));
        assert_eq!(recv(&mut r)[..5], [CLOSE, 7, 0, 0, 0]);
    }
}
