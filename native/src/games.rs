//! Games the app knows, how to tell others, and a sound to start from.
use crate::model::{BUILT_IN, EqState};

/// File name, name, and which sound suits it.
const KNOWN: [(&str, &str, usize); 26] = [
    ("dota2.exe", "Dota 2", 1),
    ("league of legends.exe", "League of Legends", 1),
    ("deadlock.exe", "Deadlock", 0),
    ("cs2.exe", "Counter-Strike 2", 0),
    ("valorant-win64-shipping.exe", "Valorant", 0),
    ("overwatch.exe", "Overwatch 2", 0),
    ("r5apex.exe", "Apex Legends", 0),
    ("r5apex_dx12.exe", "Apex Legends", 0),
    ("fortniteclient-win64-shipping.exe", "Fortnite", 0),
    ("rainbowsix.exe", "Rainbow Six Siege", 0),
    ("cod.exe", "Call of Duty", 0),
    ("tslgame.exe", "PUBG", 0),
    ("escapefromtarkov.exe", "Escape from Tarkov", 0),
    ("marvel-win64-shipping.exe", "Marvel Rivals", 0),
    ("rustclient.exe", "Rust", 0),
    ("destiny2.exe", "Destiny 2", 0),
    ("cyberpunk2077.exe", "Cyberpunk 2077", 2),
    ("eldenring.exe", "Elden Ring", 2),
    ("witcher3.exe", "The Witcher 3", 2),
    ("bg3.exe", "Baldur's Gate 3", 2),
    ("gta5.exe", "GTA V", 2),
    ("rdr2.exe", "Red Dead Redemption 2", 2),
    ("hogwartslegacy.exe", "Hogwarts Legacy", 2),
    ("rocketleague.exe", "Rocket League", 3),
    ("forzahorizon5.exe", "Forza Horizon 5", 3),
    ("helldivers2.exe", "Helldivers 2", 0),
];

/// Whether a game kicks players whose keyboard sorts out opposite keys for them.
pub fn forbids_socd(exe: &str) -> bool {
    FORBID.contains(&exe)
}

pub const FORBID: [&str; 1] = ["cs2.exe"];

/// Starting points, by kind of game.
pub const SOUNDS: [(&str, [f32; 10]); 4] = [
    ("Footsteps", BUILT_IN[2].1),
    ("Team fights", [-3., -2., -1., 0., 1., 2., 3., 3., 1., 0.]),
    ("Story", [4., 3., 1., 0., 0., 1., 2., 2., 3., 3.]),
    ("Engines", [5., 4., 2., 0., -1., 0., 1., 1., 2., 2.]),
];

pub fn known(exe: &str) -> Option<(&'static str, usize)> {
    KNOWN.iter().find(|k| k.0 == exe).map(|k| (k.1, k.2))
}

pub fn name(exe: &str) -> String {
    known(exe).map_or_else(|| crate::mixer::name(exe), |k| k.0.into())
}

pub fn sound(i: usize) -> EqState {
    let (name, gains) = SOUNDS[i.min(3)];
    EqState::from_gains(name, &gains)
}

const PLACES: [&str; 9] = [
    "\\steamapps\\common\\", "\\epic games\\", "\\riot games\\", "\\gog galaxy\\games\\", "\\gog games\\", "\\ea games\\",
    "\\ubisoft game launcher\\games\\", "\\xboxgames\\", "\\battle.net\\games\\",
];
const NEVER: [&str; 12] = [
    "wallpaper64.exe", "wallpaper32.exe", "ui32.exe", "steam.exe", "steamwebhelper.exe", "epicgameslauncher.exe", "riotclientservices.exe",
    "riotclientux.exe", "leagueclientux.exe", "crashpad_handler.exe", "obs64.exe", "blender.exe",
];

/// Whether the program in front is a game. `path` in any letters.
pub fn is_game(path: &str) -> bool {
    let path = path.to_lowercase();
    let exe = path.rsplit('\\').next().unwrap_or_default();
    if known(exe).is_some() {
        return true;
    }
    let helper = ["launcher", "setup", "crash", "helper", "install"].iter().any(|w| exe.contains(w));
    !helper && !NEVER.contains(&exe) && PLACES.iter().any(|p| path.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_told_from_everything_else() {
        assert!(is_game("D:\\SteamLibrary\\steamapps\\common\\dota 2 beta\\game\\bin\\win64\\dota2.exe"));
        assert!(is_game("C:\\Program Files (x86)\\Steam\\SteamApps\\common\\Hades\\Hades.exe"));
        for p in [
            "C:\\Program Files (x86)\\Steam\\steamapps\\common\\wallpaper_engine\\wallpaper64.exe",
            "C:\\Program Files\\Epic Games\\Launcher\\EpicGamesLauncher.exe",
            "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
            "",
        ] {
            assert!(!is_game(p), "{p}");
        }
        assert_eq!((name("dota2.exe"), name("hades.exe")), ("Dota 2".into(), "Hades".into()));
        assert!(KNOWN.iter().all(|k| k.0 == k.0.to_lowercase() && k.2 < SOUNDS.len()));
    }
}
