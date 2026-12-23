//! What a game says about itself, as a colour. Counter-Strike 2 and Dota 2 can tell another
//! program on the same PC about health, the bomb and so on ("Game State Integration"). Valve made
//! this for lights and streams: nothing is read from the game's memory, and nothing is sent to it.
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{Mutex, Once},
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 47_291;
const FILE: &str = "gamestate_integration_openperipherals.cfg";
/// The game repeats itself at least this often. After that it is over.
const FRESH: Duration = Duration::from_secs(25);
const LIMIT: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    /// 0 to 100.
    pub health: u8,
    pub flashed: bool,
    pub burning: bool,
    pub bomb: bool,
}

static NOW: Mutex<Option<(Instant, Now)>> = Mutex::new(None);

/// Nothing while no game talks, or while nobody plays in it.
pub fn now() -> Option<Now> {
    NOW.lock().ok()?.filter(|(at, _)| at.elapsed() < FRESH).map(|(_, n)| n)
}

pub fn understand(text: &[u8]) -> Option<Now> {
    let v: Value = serde_json::from_slice(text).ok()?;
    if let Some(h) = v.get("hero").filter(|h| h.get("health_percent").is_some()) {
        let alive = h.get("alive").and_then(Value::as_bool).unwrap_or(true);
        let health = h["health_percent"].as_u64()?.min(100) as u8;
        return Some(Now { health: if alive { health } else { 0 }, ..Now::default() });
    }
    // In its menu there is a player without a state.
    let s = v.get("player")?.get("state")?;
    let some = |n: &str| s.get(n).and_then(Value::as_u64).unwrap_or(0);
    Some(Now {
        health: some("health").min(100) as u8,
        flashed: some("flashed") > 60,
        burning: some("burning") > 0,
        bomb: v.pointer("/round/bomb").and_then(Value::as_str) == Some("planted"),
    })
}

/// `time` in seconds lets the bomb blink.
pub fn colour(n: Now, time: f32) -> [u8; 3] {
    match n {
        Now { flashed: true, .. } => [255; 3],
        Now { health: 0, .. } => [40, 0, 0],
        Now { burning: true, .. } => [255, 90, 0],
        Now { bomb: true, .. } if time.fract() < 0.5 => [255, 0, 0],
        // From green over yellow to red.
        Now { health, .. } => {
            let h = f32::from(health) / 100.;
            [((1. - h) * 2.).min(1.), (h * 2.).min(1.), 0.].map(|v| (v * 255.) as u8)
        }
    }
}

/// Listens on this PC only. Once is enough for as long as the app runs.
pub fn listen() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        thread::spawn(|| {
            let Ok(l) = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)) else { return };
            for s in l.incoming().flatten() {
                if let Some(n) = hear(s) && let Ok(mut now) = NOW.lock() {
                    *now = n.map(|n| (Instant::now(), n));
                }
            }
        });
    });
}

/// The outer nothing: that was no game.
fn hear(mut s: TcpStream) -> Option<Option<Now>> {
    s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    s.set_write_timeout(Some(Duration::from_millis(500))).ok()?;
    let (mut all, mut part) = (vec![], [0; 4096]);
    let end = Instant::now() + Duration::from_secs(2);
    let body = loop {
        let n = s.read(&mut part).ok().filter(|n| *n > 0)?;
        all.extend_from_slice(&part[..n]);
        if let Some(b) = body(&all)? {
            break b;
        }
        if all.len() > LIMIT || Instant::now() > end {
            return None;
        }
    };
    let said = understand(body);
    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    Some(said)
}

/// The outer nothing: not what a game sends. The inner one: more is to come.
fn body(all: &[u8]) -> Option<Option<&[u8]>> {
    let Some(at) = all.windows(4).position(|w| w == b"\r\n\r\n") else { return Some(None) };
    let head = std::str::from_utf8(&all[..at]).ok()?.to_lowercase();
    // A web page always says where it comes from.
    if !head.starts_with("post ") || head.contains("\r\norigin:") {
        return None;
    }
    let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:"))?.trim().parse().ok()?;
    if len > LIMIT {
        return None;
    }
    Some(all[at + 4..].get(..len))
}

fn config() -> String {
    format!(
        "\"OpenPeripherals\"\r\n{{\r\n\t\"uri\" \"http://127.0.0.1:{PORT}/\"\r\n\t\"timeout\" \"1.0\"\r\n\t\"buffer\" \"0.1\"\r\n\t\"throttle\" \"0.1\"\r\n\t\"heartbeat\" \"10.0\"\r\n\t\"data\"\r\n\t{{\r\n\t\t\"provider\" \"1\"\r\n\t\t\"round\" \"1\"\r\n\t\t\"player_id\" \"1\"\r\n\t\t\"player_state\" \"1\"\r\n\t\t\"hero\" \"1\"\r\n\t}}\r\n}}\r\n"
    )
}

/// The folders in which Steam keeps games.
fn libraries() -> Vec<PathBuf> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam");
    let Some(steam) = key.ok().and_then(|k| k.get_value::<String, _>("SteamPath").ok()).map(PathBuf::from) else { return vec![] };
    let list = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let mut all = paths(&list);
    if !all.contains(&steam) {
        all.push(steam);
    }
    all
}

fn paths(list: &str) -> Vec<PathBuf> {
    let parts = list.lines().filter_map(|l| l.trim().strip_prefix("\"path\""));
    parts.map(|p| PathBuf::from(p.trim().trim_matches('"').replace("\\\\", "\\"))).collect()
}

/// Each game that is installed: its name, and where its settings lie.
fn games(libraries: &[PathBuf]) -> Vec<(&'static str, PathBuf)> {
    let known = [
        ("Counter-Strike 2", "Counter-Strike Global Offensive/game/csgo/cfg", ""),
        ("Dota 2", "dota 2 beta/game/dota/cfg", "gamestate_integration"),
    ];
    let mut all = vec![];
    for l in libraries {
        for (name, cfg, sub) in known {
            let cfg = l.join("steamapps").join("common").join(cfg);
            if cfg.is_dir() {
                all.push((name, if sub.is_empty() { cfg } else { cfg.join(sub) }));
            }
        }
    }
    all
}

/// Ask the installed games to talk to this app, or no longer. Returns their names.
pub fn connect(on: bool) -> Result<Vec<&'static str>, String> {
    place(&games(&libraries()), on)
}

fn place(games: &[(&'static str, PathBuf)], on: bool) -> Result<Vec<&'static str>, String> {
    let write = |dir: &Path| -> std::io::Result<()> {
        let file = dir.join(FILE);
        if on {
            std::fs::create_dir_all(dir)?;
            std::fs::write(file, config())
        } else if file.exists() {
            std::fs::remove_file(file)
        } else {
            Ok(())
        }
    };
    for (name, dir) in games {
        write(dir).map_err(|e| format!("{name} could not be asked: {e}"))?;
    }
    Ok(games.iter().map(|g| g.0).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_understood() {
        let cs = br#"{"round":{"phase":"live","bomb":"planted"},"player":{"name":"x","state":{"health":25,"flashed":0,"burning":0}}}"#;
        let n = understand(cs).unwrap();
        assert_eq!(n, Now { health: 25, bomb: true, ..Now::default() });
        assert_eq!((colour(n, 0.1), colour(n, 0.7)), ([255, 0, 0], [255, 127, 0]));
        assert_eq!(colour(Now { health: 100, ..Now::default() }, 0.), [0, 255, 0]);
        assert_eq!(understand(br#"{"hero":{"alive":false,"health_percent":10}}"#).unwrap().health, 0);
        for none in [&br#"{"player":{"activity":"menu"}}"#[..], b"{}", b"no"] {
            assert_eq!(understand(none), None);
        }
    }

    #[test]
    fn only_a_game_is_heard() {
        let ask = b"POST / HTTP/1.1\r\nContent-Length: 4\r\n\r\nab";
        assert_eq!(body(ask), Some(None));
        assert_eq!(body(b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\nab"), Some(Some(&b"ab"[..])));
        assert_eq!(body(b"GET / HTTP/1.1\r\n\r\n"), None);
        assert_eq!(body(b"POST / HTTP/1.1\r\nOrigin: http://a\r\nContent-Length: 0\r\n\r\n"), None);
    }

    #[test]
    fn the_file_comes_and_goes() {
        let root = std::env::temp_dir().join(format!("openperipherals-gsi-{}", std::process::id()));
        let cfg = root.join("steamapps/common/dota 2 beta/game/dota/cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let g = games(std::slice::from_ref(&root));
        assert_eq!(place(&g, true).unwrap(), ["Dota 2"]);
        let file = cfg.join("gamestate_integration").join(FILE);
        assert!(std::fs::read_to_string(&file).unwrap().contains("127.0.0.1"));
        place(&g, false).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(paths("\"0\"\n{\n\t\"path\"\t\t\"D:\\\\Games\"\n}"), [PathBuf::from("D:\\Games")]);
    }
}
