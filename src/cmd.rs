//! The kdr command line. Two kinds of input share one prompt:
//!
//! * commands in the opencode / ade style, with completion:
//!   `new claude` · `right codex` · `down agy` · `swap 2` · `theme nord` · `add qwen qwen` …
//! * quick words: `cc` · `cx --model o5` · `cd ~/Downloads agy` · `npm run dev`
//!   (anything else runs in a terminal)

use crate::agents::{self, Agent};
use std::path::{Path, PathBuf};

/// What a typed line turns into when it is not a named command.
pub enum Quick {
    Nothing,
    Open { agent: Agent, dir: Option<PathBuf>, args: String },
    Cd(PathBuf),
    Run { dir: Option<PathBuf>, line: String },
    Error(String),
}

pub struct BarCmd {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub desc: &'static str,
    /// placeholder for the argument, e.g. "<agent>"
    pub arg: Option<&'static str>,
    /// runs without its argument too
    pub optional: bool,
}

const fn cmd(name: &'static str, aliases: &'static [&'static str], desc: &'static str, arg: Option<&'static str>, optional: bool) -> BarCmd {
    BarCmd { name, aliases, desc, arg, optional }
}

pub const COMMANDS: &[BarCmd] = &[
    cmd("new", &["n", "open"], "open an agent next to the others", Some("<agent>"), false),
    cmd("right", &["v", "split"], "open an agent to the right", Some("<agent>"), false),
    cmd("down", &["s", "below"], "open an agent below", Some("<agent>"), false),
    cmd("close", &["x", "kill"], "close the focused terminal", None, false),
    cmd("zoom", &["z"], "the focused terminal full size, or back", None, false),
    cmd("focus", &["f", "go"], "jump to a terminal", Some("<terminal>"), false),
    cmd("swap", &["w"], "swap the focused terminal with another", Some("<terminal>"), false),
    cmd("rotate", &["o", "flip"], "turn a pair: side by side ↔ stacked", None, false),
    cmd("tile", &["=", "equalize", "grid"], "everything side by side again", None, false),
    cmd("restart", &["r"], "restart the focused agent", None, false),
    cmd("resume", &["re", "sessions"], "past sessions of every agent", Some("<words>"), true),
    cmd("cd", &[], "work in another folder (cd ~/x agy opens an agent there)", Some("<folder>"), false),
    cmd("home", &["h", "start"], "the home workspace: start screen and input", None, false),
    cmd("workspace", &["ws", "space"], "a new workspace", None, false),
    cmd("rename", &[], "rename this workspace", Some("<name>"), false),
    cmd("theme", &["t", "colors"], "colour theme (live preview)", Some("<theme>"), false),
    cmd("effects", &["fx", "animations"], "animations on or off", None, false),
    cmd("fade", &["dim"], "dim the terminals you are not typing in", None, false),
    cmd("skip", &["yolo", "bypass"], "ϟ auto mode: new agents skip permission prompts (on/off)", None, false),
    cmd("trust", &["autotrust"], "answer 'trust this folder?' automatically", None, false),
    cmd("add", &["custom"], "add your own CLI: add <name> <command>", Some("<name> <command>"), true),
    cmd("remove", &["rm"], "remove one of your own CLIs", Some("<cli>"), false),
    cmd("sidebar", &["b"], "show or hide the workspace list", None, false),
    cmd("setup", &["design", "look"], "choose the look and effects again", None, false),
    cmd("help", &["?", "keys"], "keys, mouse and commands", None, false),
    cmd("quit", &["q", "exit"], "leave kdr", None, false),
];

pub fn find_command(word: &str) -> Option<&'static BarCmd> {
    let w = word.trim_start_matches('/').to_lowercase();
    COMMANDS.iter().find(|c| c.name == w || c.aliases.contains(&w.as_str()))
}

/// Subsequence match: score (higher is better) and the matched character positions.
pub fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let q: Vec<char> = query.to_lowercase().chars().collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let mut hits = Vec::new();
    let mut qi = 0;
    let mut score = 0;
    let mut last: Option<usize> = None;
    for (i, ch) in t.iter().enumerate() {
        if qi < q.len() && *ch == q[qi] {
            score += 10;
            if i > 0 && last == Some(i - 1) { score += 15; }
            if i == 0 || !t[i - 1].is_alphanumeric() { score += 20; }
            hits.push(i);
            last = Some(i);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    score -= (t.len() as i32 - q.len() as i32).max(0);
    Some((score, hits))
}

pub fn expand_home(raw: &str) -> PathBuf {
    let home = crate::os::home();
    if raw == "~" {
        home
    } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        home.join(rest)
    } else {
        PathBuf::from(raw)
    }
}

/// Resolve a folder the way a person means it: absolute, ~, relative to the current
/// folder, or a case-insensitive folder name here, at home, or among recent folders.
pub fn resolve_dir(raw: &str, cwd: &Path, recent: &[String]) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let p = expand_home(raw);
    let candidate = if p.is_absolute() { p } else { cwd.join(p) };
    if candidate.is_dir() {
        return candidate.canonicalize().ok().map(clean).or(Some(candidate));
    }
    if (raw.contains('/') || raw.contains('\\')) && !raw.starts_with('~') && !raw.starts_with('.') {
        return None;
    }
    let want = raw.trim_start_matches("~/").to_lowercase();
    if want.is_empty() || want.contains('/') {
        return None;
    }
    let home = crate::os::home();
    let mut places: Vec<PathBuf> = vec![cwd.to_path_buf(), home];
    places.extend(recent.iter().map(PathBuf::from));
    for place in &places {
        if let Ok(entries) = std::fs::read_dir(place) {
            for e in entries.flatten() {
                if e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name().to_string_lossy().to_lowercase() == want {
                    return Some(e.path());
                }
            }
        }
    }
    for r in recent {
        let path = PathBuf::from(r);
        if path.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == want) && path.is_dir() {
            return Some(path);
        }
    }
    for place in &places[..2] {
        if let Ok(entries) = std::fs::read_dir(place) {
            let mut hits: Vec<PathBuf> = entries.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .filter(|e| { let n = e.file_name().to_string_lossy().to_lowercase(); n.starts_with(&want) && !n.starts_with('.') })
                .map(|e| e.path()).collect();
            hits.sort();
            if hits.len() == 1 {
                return hits.pop();
            }
        }
    }
    None
}

/// Windows canonical paths start with \\?\ — show and use the plain form.
pub fn clean(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p,
    }
}

fn looks_like_path(word: &str) -> bool {
    word.starts_with('/') || word.starts_with('~') || word.starts_with("./") || word.starts_with("../") || word == "." || word == ".."
        || (word.len() >= 2 && word.as_bytes()[1] == b':') || word.starts_with(".\\")
}

/// Quick words: agent aliases, `cd <dir> [agent]`, `<dir> <agent>`, or a shell command.
pub fn parse(input: &str, cwd: &Path, recent: &[String], agents: &[Agent]) -> Quick {
    let line = input.trim();
    if line.is_empty() {
        return Quick::Nothing;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let first = words[0];

    if first == "cd" {
        let target = words.get(1).copied().unwrap_or("~");
        let Some(dir) = resolve_dir(target, cwd, recent) else {
            return Quick::Error(format!("No folder called {target}"));
        };
        return with_dir(dir, words[2.min(words.len())..].to_vec(), agents);
    }
    if let Some(agent) = agents::find(agents, first) {
        let mut dir = None;
        let mut args = Vec::new();
        for w in &words[1..] {
            if dir.is_none() && looks_like_path(w) {
                if let Some(d) = resolve_dir(w, cwd, recent) {
                    dir = Some(d);
                    continue;
                }
            }
            args.push(*w);
        }
        return Quick::Open { agent: agent.clone(), dir, args: args.join(" ") };
    }
    if looks_like_path(first) {
        if let Some(dir) = resolve_dir(first, cwd, recent) {
            return with_dir(dir, words[1..].to_vec(), agents);
        }
    }
    Quick::Run { dir: None, line: line.to_string() }
}

fn with_dir(dir: PathBuf, rest: Vec<&str>, agents: &[Agent]) -> Quick {
    match rest.first() {
        None => Quick::Cd(dir),
        Some(w) => match agents::find(agents, w) {
            Some(agent) => Quick::Open { agent: agent.clone(), dir: Some(dir), args: rest[1..].join(" ") },
            None => Quick::Run { dir: Some(dir), line: rest.join(" ") },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_words_and_commands() {
        let agents = agents::registry(&[]);
        let tmp = std::env::temp_dir().join(format!("ink-cmd-{}", std::process::id()));
        let sub = tmp.join("Downloads");
        std::fs::create_dir_all(&sub).unwrap();
        let sub = clean(sub.canonicalize().unwrap());
        match parse(&format!("cd {} agy", sub.display()), &tmp, &[], &agents) {
            Quick::Open { agent, dir, .. } => { assert_eq!(agent.id, "antigravity"); assert_eq!(dir.unwrap(), sub) }
            _ => panic!("cd <dir> agy should open antigravity"),
        }
        match parse("cd downloads", &tmp, &[], &agents) {
            Quick::Cd(dir) => assert_eq!(clean(dir.canonicalize().unwrap()), sub),
            _ => panic!("case-insensitive cd"),
        }
        match parse("cx --model o5", &tmp, &[], &agents) {
            Quick::Open { agent, dir, args } => { assert_eq!(agent.id, "codex"); assert!(dir.is_none()); assert_eq!(args, "--model o5") }
            _ => panic!("agent with args"),
        }
        assert!(matches!(parse("npm run dev", &tmp, &[], &agents), Quick::Run { .. }));
        assert_eq!(find_command("/theme").unwrap().name, "theme");
        assert_eq!(find_command("v").unwrap().name, "right");
        let (_, hits) = fuzzy("nw", "new").unwrap();
        assert_eq!(hits, vec![0, 2]);
        assert!(fuzzy("zz", "new").is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
