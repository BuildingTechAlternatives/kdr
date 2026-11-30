//! What was open when you last left kdr: workspaces, their split layout, and every
//! terminal with the agent conversation it held. Written when you quit kdr yourself
//! (ctrl+q, quit, closing the window) and opened again on the next start, so kdr
//! comes back exactly as you left it. `kdr --fresh` starts empty instead.
//!
//! `~/.config/kdr/session.json` (`%APPDATA%\kdr\session.json` on Windows).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedTab {
    /// agent id (`claude`, `codex`, `shell`, your own CLI …)
    pub agent: String,
    pub cwd: String,
    /// the conversation to resume, when the agent keeps one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// started with its bypass-permissions flag
    #[serde(default)]
    pub skip: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum SavedNode {
    Leaf { tab: SavedTab },
    /// `row`: side by side; otherwise stacked
    Split { row: bool, ratio: f32, a: Box<SavedNode>, b: Box<SavedNode> },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SavedSpace {
    pub name: String,
    pub dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<SavedNode>,
    /// focused terminal, as its position in layout order
    #[serde(default)]
    pub focus: usize,
    #[serde(default)]
    pub zoom: bool,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub version: u32,
    pub cwd: String,
    pub home: bool,
    pub active: usize,
    pub spaces: Vec<SavedSpace>,
}

impl Saved {
    pub fn terminals(&self) -> usize {
        fn count(n: &SavedNode) -> usize {
            match n { SavedNode::Leaf { .. } => 1, SavedNode::Split { a, b, .. } => count(a) + count(b) }
        }
        self.spaces.iter().filter_map(|s| s.tree.as_ref()).map(count).sum()
    }
}

pub fn path() -> PathBuf {
    crate::os::config_dir().join("session.json")
}

pub fn load() -> Option<Saved> {
    let bytes = std::fs::read(path()).ok()?;
    serde_json::from_slice::<Saved>(&bytes).ok().filter(|s| s.version == 1)
}

pub fn save(s: &Saved) {
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(s) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

/// A fresh conversation id for agents that accept one up front (Claude Code's `--session-id`).
pub fn new_uuid() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 16];
    for (i, chunk) in bytes.chunks_mut(8).enumerate() {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(now_ms());
        h.write_u32(std::process::id());
        h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed) * 2 + i as u64);
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40; // version 4
    bytes[8] = (bytes[8] & 0x3f) | 0x80; // RFC 4122 variant
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The conversation id inside a command line kdr built (`claude --resume X`, `codex resume X`,
/// `claude --session-id X`, `agy --conversation X`, `opencode --session X`).
pub fn session_in(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    words.windows(2).find_map(|w| {
        matches!(w[0], "--resume" | "-r" | "resume" | "--session-id" | "--conversation" | "--session")
            .then(|| w[1].to_string())
            .filter(|id| crate::history::valid_id(id))
    })
}

/// Pick each terminal's conversation from the agent's own history.
///
/// `tabs`: (key, started ms, conversation it was started with).
/// `found`: sessions on disk for that agent and folder (id, created ms, updated ms).
/// A terminal that was started with a known conversation keeps it (never someone else's,
/// e.g. an agent running in another window on the same folder); when nothing was ever
/// written there it starts fresh. Terminals without a known id take, in start order,
/// the first unclaimed conversation begun after they started.
pub fn assign(tabs: &[(u64, u64, Option<String>)], found: &[(String, u64, u64)]) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let mut claimed: Vec<String> = Vec::new();
    for (key, _, known) in tabs {
        if let Some(id) = known.as_ref().filter(|id| found.iter().any(|f| &f.0 == *id)) {
            out.push((*key, id.clone()));
            claimed.push(id.clone());
        }
    }
    let mut rest: Vec<&(u64, u64, Option<String>)> = tabs.iter().filter(|t| t.2.is_none()).collect();
    rest.sort_by_key(|t| t.1);
    let mut by_created: Vec<&(String, u64, u64)> = found.iter().collect();
    by_created.sort_by_key(|f| f.1);
    for (key, started, _) in rest {
        if let Some(f) = by_created.iter().find(|f| !claimed.contains(&f.0) && f.1 + 2000 >= *started) {
            claimed.push(f.0.clone());
            out.push((*key, f.0.clone()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_lines() {
        let id = new_uuid();
        assert_eq!(id.len(), 36);
        assert_eq!(&id[14..15], "4");
        assert_ne!(id, new_uuid());
        assert_eq!(session_in("claude --dangerously-skip-permissions --resume abc-1").as_deref(), Some("abc-1"));
        assert_eq!(session_in("codex --x resume 019a-b").as_deref(), Some("019a-b"));
        assert_eq!(session_in(&format!("claude --session-id {id}")), Some(id));
        assert_eq!(session_in("npm run dev"), None);
    }

    #[test]
    fn assigns_conversations() {
        // a known conversation is kept, even when another window wrote a newer one there
        let found = vec![("mine".to_string(), 4100, 4200), ("other".to_string(), 6000, 9000)];
        assert_eq!(assign(&[(1, 4000, Some("mine".into()))], &found), vec![(1, "mine".to_string())]);
        // known but never written (nothing typed): starts fresh
        assert!(assign(&[(1, 4000, Some("gone".into()))], &found).is_empty());
        // a conversation from before it started is never taken
        assert!(assign(&[(1, 9000, None)], &[("ancient".to_string(), 10, 20)]).is_empty());
        // two codex terminals: start order meets creation order
        let found = vec![("b".to_string(), 3000, 9000), ("a".to_string(), 1500, 9500)];
        let mut got = assign(&[(1, 1000, None), (2, 2500, None)], &found);
        got.sort();
        assert_eq!(got, vec![(1, "a".to_string()), (2, "b".to_string())]);
    }

    #[test]
    fn round_trips() {
        let s = Saved {
            version: 1, cwd: "/x".into(), home: false, active: 0,
            spaces: vec![SavedSpace {
                name: "x".into(), dir: "/x".into(), focus: 1, zoom: false, custom: true,
                tree: Some(SavedNode::Split {
                    row: true, ratio: 0.4,
                    a: Box::new(SavedNode::Leaf { tab: SavedTab { agent: "claude".into(), cwd: "/x".into(), session: Some("s".into()), skip: true } }),
                    b: Box::new(SavedNode::Leaf { tab: SavedTab { agent: "shell".into(), cwd: "/x/y".into(), session: None, skip: false } }),
                }),
            }],
        };
        let back: Saved = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.terminals(), 2);
    }
}
