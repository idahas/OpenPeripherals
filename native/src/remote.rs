//! A small page for a phone in the same network. Off until the user wants it. Whoever knows the
//! long random part of the address can use it, so it is made new whenever the user asks.
use std::{
    io::{self, Read, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

const PAGE: &str = include_str!("../assets/remote.html");
const PORT: u16 = 47800;
/// At once.
const MOST: usize = 12;
const LONGEST: usize = 8192;

pub enum Ask {
    /// What to show, as JSON.
    State,
    Do(String),
}

/// 128 random bits. Empty if Windows has none to give, and then nothing is started.
pub fn new_key() -> String {
    let mut b = [0u8; 16];
    let ok = unsafe { BCryptGenRandom(std::ptr::null_mut(), b.as_mut_ptr(), 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG) } == 0;
    if ok { b.iter().map(|x| format!("{x:02x}")).collect() } else { String::new() }
}

pub fn good_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The address other devices at home reach this computer by. Nothing is sent for this.
fn home() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(a) if a.is_private() => Some(a),
        _ => None,
    }
}

fn near(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => a.is_private() || a.is_loopback(),
        IpAddr::V6(_) => false,
    }
}

/// Runs until dropped.
pub struct Remote {
    stop: Arc<AtomicBool>,
    pub port: u16,
    key: String,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Remote {
    pub fn start(key: &str, only_here: bool, ask: impl Fn(Ask) -> Option<String> + Send + Sync + 'static) -> io::Result<Remote> {
        let at = if only_here { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
        Self::on(at, PORT, key, ask)
    }

    fn on(at: Ipv4Addr, port: u16, key: &str, ask: impl Fn(Ask) -> Option<String> + Send + Sync + 'static) -> io::Result<Remote> {
        if !good_key(key) {
            return Err(io::Error::other("Windows gave no random number."));
        }
        let door = TcpListener::bind((at, port)).or_else(|_| TcpListener::bind((at, 0)))?;
        door.set_nonblocking(true)?;
        let port = door.local_addr()?.port();
        let stop = Arc::<AtomicBool>::default();
        let (stopped, prefix, ask) = (stop.clone(), format!("/{key}/"), Arc::new(ask));
        thread::spawn(move || {
            let busy = Arc::<AtomicUsize>::default();
            while !stopped.load(Ordering::Relaxed) {
                let Ok((s, from)) = door.accept() else {
                    thread::sleep(Duration::from_millis(60));
                    continue;
                };
                if !near(SocketAddr::ip(&from)) || busy.load(Ordering::Relaxed) >= MOST {
                    continue;
                }
                busy.fetch_add(1, Ordering::Relaxed);
                let (busy, prefix, ask) = (busy.clone(), prefix.clone(), ask.clone());
                thread::spawn(move || {
                    let _ = serve(s, &prefix, &*ask);
                    busy.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Ok(Remote { stop, port, key: key.into() })
    }

    pub fn address(&self) -> Option<String> {
        Some(format!("http://{}:{}/{}/", home()?, self.port, self.key))
    }
}

fn serve(mut s: TcpStream, prefix: &str, ask: &dyn Fn(Ask) -> Option<String>) -> io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.set_write_timeout(Some(Duration::from_secs(3)))?;
    let end = Instant::now() + Duration::from_secs(5);
    let (mut data, mut part) = (vec![], [0u8; 1024]);
    let head = loop {
        if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = s.read(&mut part)?;
        if n == 0 || data.len() > LONGEST || Instant::now() > end {
            return Ok(());
        }
        data.extend_from_slice(&part[..n]);
    };
    let text = String::from_utf8_lossy(&data[..head]).into_owned();
    let mut first = text.lines().next().unwrap_or_default().split(' ');
    let (method, path) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let answer = match (method, path.strip_prefix(prefix)) {
        ("GET", Some("")) => Some(("text/html; charset=utf-8", PAGE.to_string())),
        ("GET", Some("state")) => ask(Ask::State).map(|t| ("application/json", t)),
        ("POST", Some("do")) => {
            let length = text.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("content-length"));
            let length = length.and_then(|(_, v)| v.trim().parse::<usize>().ok()).unwrap_or(0).min(400);
            while data.len() < head + length && Instant::now() < end {
                let n = s.read(&mut part)?;
                if n == 0 {
                    break;
                }
                data.extend_from_slice(&part[..n]);
            }
            let body = &data[head..data.len().min(head + length)];
            let command = std::str::from_utf8(body).ok().map(str::trim).filter(|c| crate::command::for_phone(c) && !c.contains(['\r', '\n']));
            command.and_then(|c| ask(Ask::Do(c.into()))).map(|t| ("text/plain; charset=utf-8", t))
        }
        _ => None,
    };
    let (status, kind, body) = answer.map_or(("404 Not Found", "text/plain", String::new()), |(k, b)| ("200 OK", k, b));
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The address as a picture for the phone's camera: a drawing and its width.
pub fn picture(text: &str) -> Option<(String, i32)> {
    let q = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let mut path = String::new();
    for y in 0..q.size() {
        let mut x = 0;
        while x < q.size() {
            let wide = (x..q.size()).take_while(|x| q.get_module(*x, y)).count() as i32;
            if wide > 0 {
                path += &format!("M {x} {y} h {wide} v 1.06 h -{wide} z ");
            }
            x += wide + 1;
        }
    }
    Some((path, q.size()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn talk(port: u16, text: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(text.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn only_the_right_address_and_harmless_commands_work() {
        let key = new_key();
        assert!(good_key(&key) && key != new_key());
        let heard = Arc::new(Mutex::new(vec![]));
        let list = heard.clone();
        let r = Remote::on(Ipv4Addr::LOCALHOST, 0, &key, move |a| {
            Some(match a {
                Ask::State => "{}".into(),
                Ask::Do(c) => {
                    list.lock().unwrap().push(c);
                    "ok".into()
                }
            })
        })
        .unwrap();
        let get = |p: &str| talk(r.port, &format!("GET {p} HTTP/1.1\r\n\r\n"));
        let post = |c: &str| talk(r.port, &format!("POST /{key}/do HTTP/1.1\r\nContent-Length: {}\r\n\r\n{c}", c.len()));
        assert!(get(&format!("/{key}/")).contains("<!doctype html>"));
        assert!(get(&format!("/{key}/state")).ends_with("{}"));
        for p in ["/", "/state", "/00000000000000000000000000000000/", &format!("/{key}/../x")] {
            assert!(get(p).starts_with("HTTP/1.1 404"), "{p}");
        }
        assert!(post("scene Späte Nacht").starts_with("HTTP/1.1 200"));
        assert!(post("type rm").starts_with("HTTP/1.1 404") && post("open calc").starts_with("HTTP/1.1 404"));
        assert!(get(&format!("/{key}/do")).starts_with("HTTP/1.1 404"));
        assert_eq!(*heard.lock().unwrap(), ["scene Späte Nacht"]);
        assert!(Remote::on(Ipv4Addr::LOCALHOST, 0, "", |_| None).is_err());
    }

    #[test]
    fn only_the_home_network() {
        assert!(near("192.168.1.4".parse().unwrap()) && near("127.0.0.1".parse().unwrap()));
        assert!(!near("8.8.8.8".parse().unwrap()) && !near("::1".parse().unwrap()));
    }

    #[test]
    fn the_address_fits_a_picture() {
        let (path, size) = picture(&format!("http://192.168.100.100:47800/{}/", new_key())).unwrap();
        assert!(size > 20 && path.starts_with("M 0 0 h 7 "));
    }
}
