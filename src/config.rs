//! Persistent settings: `~/.config/kdr/config.json` (`%APPDATA%\kdr\config.json` on Windows).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One of your own CLIs, e.g. `{ "name": "Qwen", "command": "qwen", "icon": "◆", "color": "#8b7bff" }`.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct CustomCli {
    pub id: String,
    pub name: String,
    /// program plus any fixed arguments
    pub command: String,
    pub aliases: Vec<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
    /// its "don't ask for permission" flag, if it has one
    pub skip: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    /// First-run setup done (theme and effects chosen).
    pub onboarded: bool,
    pub theme: String,
    /// Animations: intro, ink wipes, pulses, typing titles.
    pub effects: bool,
    /// Dim the terminals you are not typing in.
    pub fade: bool,
    /// Start agents with their skip-permissions flag.
    pub skip: bool,
    /// Answer agents' "do you trust this folder?" prompts automatically.
    pub auto_trust: bool,
    /// Play the ink intro when starting (with effects on).
    pub intro: bool,
    pub sidebar: bool,
    pub custom: Vec<CustomCli>,
    /// Folders worked in, most recent first.
    pub recent: Vec<String>,
    /// Command line history, oldest first.
    pub history: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            onboarded: false, theme: "kdr".into(), effects: true, fade: true, skip: false, auto_trust: true,
            intro: true, sidebar: true, custom: Vec::new(), recent: Vec::new(), history: Vec::new(),
        }
    }
}

pub fn path() -> PathBuf {
    crate::os::config_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let read = |p: PathBuf| std::fs::read(p).ok().and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok());
        if let Some(c) = read(path()) {
            return c;
        }
        Config::default()
    }

    pub fn save(&self) {
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            // write-then-rename so a crash never leaves a half file
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }

    pub fn remember_dir(&mut self, dir: &str) {
        self.recent.retain(|d| d != dir);
        self.recent.insert(0, dir.to_string());
        self.recent.truncate(12);
    }

    pub fn remember_line(&mut self, line: &str) {
        if line.trim().is_empty() || self.history.last().is_some_and(|l| l == line) {
            return;
        }
        self.history.push(line.to_string());
        let extra = self.history.len().saturating_sub(200);
        self.history.drain(..extra);
    }
}
