use rgb_core::UiPrefs;
use std::time::{Duration, Instant};

// Match foreground executables only. No game hooks, process scans or launcher detection.
const GAMES: &[&str] = &[
    "valorant-win64-shipping.exe",
    "valorant.exe",
    "robloxplayerbeta.exe",
    "robloxplayer.exe",
    "cs2.exe",
    "league of legends.exe",
    "fortniteclient-win64-shipping.exe",
    "r5apex.exe",
    "r5apex_dx12.exe",
    "overwatch.exe",
    "dota2.exe",
    "rocketleague.exe",
    "tslgame.exe",
    "rainbowsix.exe",
    "rainbowsix_dx11.exe",
    "rainbowsix_vulkan.exe",
    "cod.exe",
    "gta5.exe",
    "gta5_enhanced.exe",
    "rdr2.exe",
    "minecraft.windows.exe",
    "eldenring.exe",
    "cyberpunk2077.exe",
    "pathofexile.exe",
    "pathofexilesteam.exe",
    "wow.exe",
    "destiny2.exe",
    "deadbydaylight-win64-shipping.exe",
    "helldivers2.exe",
    "bf2042.exe",
    "marvel-win64-shipping.exe",
    "genshinimpact.exe",
    "rustclient.exe",
    "warframe.x64.exe",
];

#[derive(Default)]
pub struct AutoEco {
    in_game: bool,
    left_game: Option<Instant>,
    high_cpu: bool,
    transition: Option<Instant>,
    last_cpu: Option<Instant>,
}

impl AutoEco {
    pub fn foreground(&mut self, exe: &str, prefs: &UiPrefs) {
        let game = prefs.auto_games
            && (GAMES.contains(&exe)
                || prefs
                    .extra_games
                    .iter()
                    .any(|name| super::normalize_exe_match(name, exe)));
        if !prefs.auto_games || game {
            self.left_game = None;
        } else if self.in_game {
            self.left_game = Some(Instant::now());
        }
        self.in_game = game;
        if !prefs.auto_cpu {
            self.high_cpu = false;
            self.transition = None;
        }
    }

    pub fn keep_ambilight(&self, prefs: &UiPrefs) -> bool {
        self.in_game && prefs.auto_games && prefs.keep_ambilight
    }

    pub fn reason(&self, prefs: &UiPrefs) -> Option<&'static str> {
        if prefs.auto_games && (self.in_game || self.left_game.is_some()) {
            Some("game")
        } else if prefs.auto_cpu && self.high_cpu {
            Some("cpu")
        } else {
            None
        }
    }

    pub fn due(&self) -> bool {
        self.last_cpu
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
    }

    pub fn poll(&mut self, load: f32) {
        self.last_cpu = Some(Instant::now());
        if self
            .left_game
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(10))
        {
            self.left_game = None;
        }
        let (crossed, seconds) = if self.high_cpu {
            (load < 0.60, 15)
        } else {
            (load >= 0.80, 3)
        };
        if !crossed {
            self.transition = None;
        } else if self.transition.get_or_insert_with(Instant::now).elapsed()
            >= Duration::from_secs(seconds)
        {
            self.high_cpu = !self.high_cpu;
            self.transition = None;
        }
    }
}
