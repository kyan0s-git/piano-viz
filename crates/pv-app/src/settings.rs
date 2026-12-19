//! What the app remembers between runs: a small TOML file in the
//! platform's config directory. Unknown or missing keys fall back to
//! defaults, and a broken file is set aside rather than fatal.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Most recent files kept in File > Open recent.
const RECENT: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// A built-in Design id, or a path to a Design file or folder.
    pub design: Option<String>,
    pub volume: f32,
    pub low_latency: bool,
    pub panels: bool,
    pub reduce_motion: bool,
    /// Interface size on top of the system's DPI scaling.
    pub ui_scale: f32,
    /// Seconds the picture is drawn ahead of the sound.
    pub picture_offset: f32,
    /// Index into the velocity curves.
    pub touch: u8,
    /// MIDI channels heard, one bit each.
    pub channels: u16,
    /// MIDI devices to connect to when they're present.
    pub devices: Vec<String>,
    pub play_along: bool,
    pub every_track_on_piano: bool,
    /// The room around the piano: an index into `Room::ALL`.
    pub room: u8,
    /// How files are played: "auto", "expressive", "clean" or "off".
    pub performance: String,
    /// Strength of expressive playing, 1.0 natural.
    pub expression: f32,
    pub export: ExportPrefs,
    pub recent: Vec<PathBuf>,
    /// The MIDI file open when the app last closed: reopened, paused.
    pub last_midi: Option<PathBuf>,
    /// A SoundFont in place of the built-in piano, reloaded on start.
    pub soundfont: Option<PathBuf>,
    /// Every setting shown, rather than the few most people need.
    pub advanced: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportPrefs {
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub crf: u8,
    pub smoothing: u32,
    pub audio: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            design: None,
            volume: 1.0,
            low_latency: false,
            panels: true,
            reduce_motion: false,
            ui_scale: 1.0,
            picture_offset: 0.0,
            touch: 0,
            channels: u16::MAX,
            devices: Vec::new(),
            play_along: false,
            every_track_on_piano: true,
            room: 2,
            performance: "auto".into(),
            expression: 1.0,
            export: ExportPrefs::default(),
            recent: Vec::new(),
            last_midi: None,
            soundfont: None,
            advanced: false,
        }
    }
}

impl Default for ExportPrefs {
    fn default() -> Self {
        Self {
            format: "mp4".into(),
            width: 1920,
            height: 1080,
            fps_num: 60,
            fps_den: 1,
            crf: 18,
            smoothing: 2,
            audio: true,
        }
    }
}

impl Settings {
    /// `piano-viz/settings.toml` under the platform's config directory.
    pub fn path() -> Option<PathBuf> {
        config_dir().map(|d| d.join("piano-viz").join("settings.toml"))
    }

    pub fn load() -> Self {
        Self::path().map(|p| Self::load_from(&p)).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::default() };
        match toml::from_str::<Settings>(&text) {
            Ok(s) => s.sanitized(),
            Err(_) => {
                // Keep the bad file for whoever wants to look, start fresh.
                let _ = std::fs::rename(path, path.with_extension("toml.bad"));
                Self::default()
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else { return Ok(()) };
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        // Write then rename, so a crash mid-write never leaves half a file.
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }

    fn sanitized(mut self) -> Self {
        let finite = |v: f32, d: f32| if v.is_finite() { v } else { d };
        self.volume = finite(self.volume, 1.0).clamp(0.0, 1.5);
        self.expression = finite(self.expression, 1.0).clamp(0.0, 1.5);
        self.ui_scale = finite(self.ui_scale, 1.0).clamp(0.75, 2.0);
        self.picture_offset = finite(self.picture_offset, 0.0).clamp(-0.15, 0.15);
        self.recent.truncate(RECENT);
        self.export.width = self.export.width.clamp(16, 16384);
        self.export.height = self.export.height.clamp(16, 16384);
        self.export.fps_den = self.export.fps_den.max(1);
        self.export.fps_num = self.export.fps_num.clamp(1, 1000);
        self.export.smoothing = self.export.smoothing.clamp(1, 4);
        self
    }

    /// Put `path` at the top of the recent list.
    pub fn opened(&mut self, path: &Path) {
        let p = path.to_path_buf();
        self.recent.retain(|r| *r != p);
        self.recent.insert(0, p);
        self.recent.truncate(RECENT);
    }
}

/// Settings names for the performance modes.
pub fn mode_name(m: pv_core::perform::Mode) -> &'static str {
    use pv_core::perform::Mode::*;
    match m {
        Auto => "auto",
        Expressive => "expressive",
        Clean => "clean",
        Off => "off",
    }
}

pub fn mode_from(name: &str) -> pv_core::perform::Mode {
    use pv_core::perform::Mode::*;
    match name {
        "expressive" => Expressive,
        "clean" => Clean,
        "off" => Off,
        _ => Auto,
    }
}

fn config_dir() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pv-settings-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("settings.toml")
    }

    #[test]
    fn round_trips() {
        let p = tmp("rt");
        let mut s = Settings { volume: 0.5, picture_offset: 0.02, touch: 2, ..Default::default() };
        s.devices.push("Digital Piano".into());
        s.opened(Path::new("/music/a.mid"));
        s.save_to(&p).unwrap();
        assert_eq!(Settings::load_from(&p), s);
    }

    #[test]
    fn missing_keys_take_defaults_and_bad_values_are_clamped() {
        let p = tmp("partial");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "volume = 9.0\npicture_offset = nan\n[export]\nwidth = 0\n").unwrap();
        let s = Settings::load_from(&p);
        assert_eq!(s.volume, 1.5);
        assert_eq!(s.picture_offset, 0.0);
        assert_eq!(s.export.width, 16);
        assert_eq!(s.export.height, 1080);
        assert!(s.panels);
    }

    #[test]
    fn a_broken_file_is_set_aside() {
        let p = tmp("broken");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "this is = = not toml").unwrap();
        assert_eq!(Settings::load_from(&p), Settings::default());
        assert!(p.with_extension("toml.bad").exists());
    }

    #[test]
    fn recent_files_are_unique_newest_first_and_capped() {
        let mut s = Settings::default();
        for i in 0..12 {
            s.opened(Path::new(&format!("/m/{i}.mid")));
        }
        s.opened(Path::new("/m/5.mid"));
        assert_eq!(s.recent.len(), RECENT);
        assert_eq!(s.recent[0], Path::new("/m/5.mid"));
        assert_eq!(s.recent.iter().filter(|p| p.ends_with("5.mid")).count(), 1);
    }
}
