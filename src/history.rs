//! Past CLI conversations for one folder, so a click resumes them.
//!
//! Session file layouts follow Orca's ai-vault scanners (MIT, stablyai),
//! re-checked against the files these CLIs write today.

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub cli: String,
    pub id: String,
    pub title: String,
    pub updated: u64,
    pub created: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    pub cwd: String,
}

#[derive(Default)]
pub struct Cache {
    /// path → (mtime, size, parsed entry or None when the file is not a usable session)
    files: Mutex<HashMap<PathBuf, (u64, u64, Option<Entry>)>>,
    /// Codex rollout metadata; the first line never changes after it is written.
    codex_meta: Mutex<HashMap<PathBuf, (String, String, u64)>>,
}

fn home() -> PathBuf {
    // USERPROFILE: Windows (the CLI shares this file and runs there natively)
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn claude_home(profile: Option<&str>) -> PathBuf {
    crate::profiles::home_for("claude", profile)
        .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from))
        .unwrap_or_else(|| home().join(".claude"))
}

pub fn claude_project(cwd: &str, profile: Option<&str>) -> PathBuf {
    claude_home(profile).join("projects").join(claude_dir_name(cwd))
}

pub fn commandcode_project(cwd: &str) -> PathBuf {
    home().join(".commandcode/projects").join(commandcode_dir_name(cwd))
}

fn agy_root() -> PathBuf {
    home().join(".gemini/antigravity-cli")
}

fn codex_root(profile: Option<&str>) -> PathBuf {
    crate::profiles::home_for("codex", profile)
        .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
        .unwrap_or_else(|| home().join(".codex"))
}

pub fn opencode_db() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share"));
    base.join("opencode/opencode.db")
}

pub fn open_readonly(path: &Path) -> Option<rusqlite::Connection> {
    use rusqlite::{Connection, OpenFlags};
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_millis(200));
    Some(conn)
}

fn file_created(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.created())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |t| t.as_millis() as u64)
}

fn folders(cwd: &str) -> Vec<String> {
    let cwd = norm(cwd);
    let canonical = std::fs::canonicalize(&cwd).ok().and_then(|p| p.into_os_string().into_string().ok());
    let mut paths = vec![cwd.clone()];
    if let Some(path) = canonical.filter(|p| p != &cwd) {
        paths.push(path);
    }
    paths
}

fn mtime_ms(p: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
    Some((t, m.len()))
}

fn norm(cwd: &str) -> String {
    let t = cwd.trim_end_matches('/');
    if t.is_empty() { "/".into() } else { t.into() }
}

/// Claude Code stores projects under the cwd with every non-alphanumeric char replaced by '-'.
pub fn claude_dir_name(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

pub fn valid_id(id: &str) -> bool {
    id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) && id.len() <= 128
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b':'))
}

pub fn transcript(cli: &str, id: &str, cwd: &str, profile: Option<&str>) -> Option<PathBuf> {
    if !valid_id(id) || (profile.is_some() && crate::profiles::home_for(cli, profile).is_none()) {
        return None;
    }
    match cli {
        "claude" | "commandcode" => folders(cwd).into_iter().find_map(|cwd| {
            let dir = if cli == "claude" { claude_project(&cwd, profile) } else { commandcode_project(&cwd) };
            let path = dir.join(format!("{id}.jsonl"));
            path.is_file().then_some(path)
        }),
        "codex" => {
            let base = codex_root(profile);
            let suffix = format!("-{id}.jsonl");
            let mut files = Vec::new();
            for root in ["sessions", "archived_sessions"] {
                walk_jsonl(&base.join(root), 4, &mut files);
            }
            files.into_iter().find(|p| {
                p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&suffix))
                    && codex_meta(p).is_some_and(|(actual, _, _)| actual == id)
            })
        }
        _ => None,
    }
}

/// Command Code: lowercase, no leading slash, separators as '-'.
pub fn commandcode_dir_name(cwd: &str) -> String {
    cwd.trim_start_matches('/')
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect()
}

fn read_tail(path: &Path, max: u64) -> String {
    let Ok(mut f) = File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    let _ = f.take(max).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

fn read_head(path: &Path, max: u64) -> String {
    let Ok(f) = File::open(path) else { return String::new() };
    let mut buf = Vec::new();
    let _ = f.take(max).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

fn short(s: &str) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 80 {
        one.chars().take(79).collect::<String>() + "…"
    } else {
        one
    }
}

fn user_text(v: &Value) -> Option<String> {
    let content = v.get("message")?.get("content")?;
    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| (p.get("type")?.as_str()? == "text").then(|| p.get("text")?.as_str()).flatten())
            .collect::<Vec<_>>()
            .join(" "),
        _ => return None,
    };
    let t = text.trim();
    // Skip command wrappers and tool results that Claude logs as user turns.
    if t.is_empty() || t.starts_with('<') || t.starts_with('[') {
        return None;
    }
    Some(t.to_string())
}

pub fn parse_claude(path: &Path, cwd: &str, mtime: u64) -> Option<Entry> {
    let id = path.file_stem()?.to_string_lossy().into_owned();
    let tail = read_tail(path, 512 * 1024);
    let mut custom = None;
    let mut ai = None;
    let mut last_prompt = None;
    for line in tail.lines() {
        if !(line.contains("\"custom-title\"") || line.contains("\"ai-title\"") || line.contains("\"last-prompt\"")) {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        match v.get("type").and_then(Value::as_str) {
            Some("custom-title") => custom = v.get("customTitle").and_then(Value::as_str).map(str::to_string),
            Some("ai-title") => ai = v.get("aiTitle").and_then(Value::as_str).map(str::to_string),
            Some("last-prompt") => {
                last_prompt = v.get("lastPrompt").and_then(Value::as_str).map(str::to_string).or(last_prompt)
            }
            _ => {}
        }
    }
    let mut first_prompt = None;
    if custom.is_none() && ai.is_none() && last_prompt.is_none() {
        for line in read_head(path, 512 * 1024).lines() {
            if !line.contains("\"type\":\"user\"") {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                if let Some(t) = user_text(&v) {
                    first_prompt = Some(t);
                    break;
                }
            }
        }
    }
    let title = custom.or(ai).or(last_prompt).or(first_prompt)?;
    Some(Entry { cli: "claude".into(), id, title: short(&title), updated: mtime, created: file_created(path), profile_id: None, cwd: cwd.into() })
}

fn scan_claude(cache: &Cache, cwd: &str, profile: Option<&str>, out: &mut Vec<Entry>) {
    let dir = claude_project(cwd, profile);
    scan_dir_cached(cache, &dir, |p| p.extension().is_some_and(|e| e == "jsonl"), |p, m| parse_claude(p, cwd, m), out);
}

fn scan_commandcode(cache: &Cache, cwd: &str, out: &mut Vec<Entry>) {
    let dir = commandcode_project(cwd);
    scan_dir_cached(
        cache,
        &dir,
        |p| {
            let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            n.ends_with(".jsonl") && !n.ends_with(".checkpoints.jsonl")
        },
        |p, m| {
            let id = p.file_name()?.to_string_lossy().trim_end_matches(".jsonl").to_string();
            let meta = p.with_file_name(format!("{id}.meta.json"));
            let title = std::fs::read_to_string(meta)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v.get("title").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| "Command Code session".into());
            Some(Entry { cli: "commandcode".into(), id, title: short(&title), updated: m, created: file_created(p), profile_id: None, cwd: cwd.into() })
        },
        out,
    );
}

fn scan_dir_cached(
    cache: &Cache,
    dir: &Path,
    want: impl Fn(&Path) -> bool,
    parse: impl Fn(&Path, u64) -> Option<Entry>,
    out: &mut Vec<Entry>,
) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if !want(&p) {
            continue;
        }
        let Some((mt, size)) = mtime_ms(&p) else { continue };
        let cached = cache.files.lock().ok().and_then(|m| m.get(&p).cloned());
        let entry = match cached {
            Some((cmt, csize, entry)) if cmt == mt && csize == size => entry,
            _ => {
                let entry = parse(&p, mt);
                if let Ok(mut m) = cache.files.lock() {
                    m.insert(p.clone(), (mt, size, entry.clone()));
                }
                entry
            }
        };
        if let Some(entry) = entry {
            out.push(entry);
        }
    }
}

fn walk_jsonl(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                walk_jsonl(&p, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

pub fn codex_meta(path: &Path) -> Option<(String, String, u64)> {
    let f = File::open(path).ok()?;
    let mut line = String::new();
    BufReader::new(f.take(4 * 1024 * 1024)).read_line(&mut line).ok()?;
    let v: Value = serde_json::from_str(&line).ok()?;
    if v.get("type")?.as_str()? != "session_meta" {
        return None;
    }
    let p = v.get("payload")?;
    let id = p.get("id").or_else(|| p.get("session_id"))?.as_str()?.to_string();
    let cwd = p.get("cwd")?.as_str()?.to_string();
    let created = crate::stamp::ts_ms(p).max(crate::stamp::ts_ms(&v));
    Some((id, cwd, created))
}

fn scan_codex(cache: &Cache, cwd: &str, profile: Option<&str>, out: &mut Vec<Entry>) {
    let base = codex_root(profile);
    let mut files = Vec::new();
    walk_jsonl(&base.join("sessions"), 4, &mut files);
    let mut names: Option<HashMap<String, String>> = None;
    for p in files {
        let meta = {
            let mut m = cache.codex_meta.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(v) = m.get(&p) {
                Some(v.clone())
            } else {
                let v = codex_meta(&p);
                if let Some(meta) = &v {
                    m.insert(p.clone(), meta.clone());
                }
                v
            }
        };
        let Some((id, scwd, created)) = meta else { continue };
        if norm(&scwd) != cwd {
            continue;
        }
        let names = names.get_or_insert_with(|| {
            let mut map = HashMap::new();
            if let Ok(s) = std::fs::read_to_string(base.join("session_index.jsonl")) {
                for line in s.lines() {
                    if let Ok(v) = serde_json::from_str::<Value>(line) {
                        if let (Some(id), Some(name)) =
                            (v.get("id").and_then(Value::as_str), v.get("thread_name").and_then(Value::as_str))
                        {
                            map.insert(id.to_string(), name.to_string());
                        }
                    }
                }
            }
            map
        });
        let updated = mtime_ms(&p).map(|m| m.0).unwrap_or(0);
        let title = names.get(&id).cloned().unwrap_or_else(|| "Codex session".into());
        out.push(Entry { cli: "codex".into(), id, title: short(&title), updated, created, profile_id: None, cwd: cwd.into() });
    }
}

pub fn parse_agy_history(text: &str, cwd: &str) -> Vec<Entry> {
    let mut by_id: HashMap<String, Entry> = HashMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(id) = v.get("conversationId").and_then(Value::as_str) else { continue };
        if v.get("workspace").and_then(Value::as_str).map(norm).as_deref() != Some(cwd) {
            continue;
        }
        let ts = v.get("timestamp").and_then(Value::as_u64).unwrap_or(0);
        let display = v.get("display").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let e = by_id.entry(id.to_string()).or_insert_with(|| Entry {
            cli: "antigravity".into(),
            id: id.to_string(),
            title: String::new(),
            updated: ts,
            created: ts,
            profile_id: None,
            cwd: cwd.into(),
        });
        e.updated = e.updated.max(ts);
        e.created = e.created.min(ts);
        if e.title.is_empty() && !display.is_empty() && !display.starts_with('/') {
            e.title = short(&display);
        }
    }
    by_id
        .into_values()
        .map(|mut e| {
            if e.title.is_empty() {
                e.title = "Antigravity conversation".into();
            }
            e
        })
        .collect()
}

fn scan_agy(cwd: &str, out: &mut Vec<Entry>) {
    let root = agy_root();
    let p = root.join("history.jsonl");
    if let Ok(text) = std::fs::read_to_string(p) {
        out.extend(parse_agy_history(&text, cwd).into_iter().filter(|e| agy_exists(&root, &e.id)));
    }
}

fn scan_opencode(cwd: &str, out: &mut Vec<Entry>) {
    let Some(conn) = open_readonly(&opencode_db()) else {
        return;
    };
    for table in ["session_v2", "session"] {
        let sql = format!(
            "SELECT id, COALESCE(title, slug, ''), time_updated, time_created FROM {table} \
             WHERE directory = ?1 AND parent_id IS NULL AND time_archived IS NULL \
             ORDER BY time_updated DESC LIMIT 40"
        );
        let Ok(mut stmt) = conn.prepare(&sql) else { continue };
        let rows = stmt.query_map([cwd], |r| {
            Ok(Entry {
                cli: "opencode".into(),
                id: r.get::<_, String>(0)?,
                title: short(&r.get::<_, String>(1)?),
                updated: r.get::<_, i64>(2)? as u64,
                created: r.get::<_, i64>(3)? as u64,
                profile_id: None,
                cwd: cwd.into(),
            })
        });
        if let Ok(rows) = rows {
            out.extend(rows.flatten());
            return;
        }
    }
}

fn agy_exists(root: &Path, id: &str) -> bool {
    valid_id(id) && ["db", "pb"].iter().any(|ext| root.join("conversations").join(format!("{id}.{ext}")).is_file())
}

/// Whether a CLI conversation still exists on disk (None when it cannot be told).
pub fn session_exists(cli: &str, id: &str, cwd: &str, profile_id: Option<&str>) -> Option<bool> {
    let (cli, id, cwd) = (cli.to_owned(), id.to_owned(), cwd.to_owned());
    let profile_id = profile_id.map(str::to_owned);
    if !valid_id(&id) {
        return Some(false);
    }
    if profile_id.is_some() && crate::profiles::home_for(&cli, profile_id.as_deref()).is_none() {
        return Some(false);
    }
    match cli.as_str() {
        "codex" | "claude" | "commandcode" => Some(transcript(&cli, &id, &cwd, profile_id.as_deref()).is_some()),
        "antigravity" => Some(agy_exists(&agy_root(), &id)),
        "opencode" => {
            let db = opencode_db();
            if !db.exists() {
                return Some(false);
            }
            let conn = open_readonly(&db)?;
            for table in ["session_v2", "session"] {
                let sql = format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1 AND time_archived IS NULL)");
                if let Ok(exists) = conn.query_row(&sql, [&id], |row| row.get::<_, bool>(0)) {
                    return Some(exists);
                }
            }
            None
        }
        _ => None,
    }
}

/// Past conversations of every supported CLI for a folder (and its subfolders), newest first.
pub fn history_list(
    cache: &Cache,
    cwd: &str,
    profile_id: Option<&str>,
    profile_cli: Option<&str>,
) -> Vec<Entry> {
    let (cwd, profile_id, profile_cli) = (cwd.to_owned(), profile_id.map(str::to_owned), profile_cli.map(str::to_owned));
    let profile = profile_id.as_deref();
    let cli = profile_cli.as_deref();
    if profile.is_some() && cli.and_then(|c| crate::profiles::home_for(c, profile)).is_none() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for path in folders(&cwd) {
        let wants = |name| cli.is_none_or(|c| c == name);
        if wants("claude") {
            scan_claude(cache, &path, profile, &mut out);
        }
        if wants("codex") {
            scan_codex(cache, &path, profile, &mut out);
        }
        if wants("antigravity") {
            scan_agy(&path, &mut out);
        }
        if wants("opencode") {
            scan_opencode(&path, &mut out);
        }
        if wants("commandcode") {
            scan_commandcode(cache, &path, &mut out);
        }
    }
    out.sort_by(|a, b| b.updated.cmp(&a.updated));
    let mut seen = std::collections::HashSet::new();
    out.retain(|entry| seen.insert((entry.cli.clone(), entry.id.clone())));
    out.truncate(80);
    if profile_id.is_some() {
        for entry in &mut out {
            entry.profile_id = profile_id.clone();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_project_dirs() {
        assert_eq!(claude_dir_name("/home/me/Code/my-app"), "-home-me-Code-my-app");
        assert_eq!(claude_dir_name("/home/me/my.app"), "-home-me-my-app");
        assert_eq!(commandcode_dir_name("/home/me/Documents/Alpine"), "home-me-documents-alpine");
    }

    #[test]
    fn parses_claude_titles() {
        let dir = std::env::temp_dir().join(format!("kdr-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("abc-123.jsonl");
        std::fs::write(
            &p,
            concat!(
                "{\"type\":\"mode\",\"sessionId\":\"abc-123\"}\n",
                "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"fix the build please\"}}\n",
                "{\"type\":\"ai-title\",\"aiTitle\":\"Fix build\",\"sessionId\":\"abc-123\"}\n"
            ),
        )
        .unwrap();
        let e = parse_claude(&p, "/x", 5).unwrap();
        assert_eq!((e.id.as_str(), e.title.as_str()), ("abc-123", "Fix build"));
        std::fs::write(&p, "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"hello   world\"}]}}\n").unwrap();
        assert_eq!(parse_claude(&p, "/x", 5).unwrap().title, "hello world");
        std::fs::write(&p, "{\"type\":\"mode\"}\n").unwrap();
        assert!(parse_claude(&p, "/x", 5).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn groups_agy_history_by_conversation() {
        let text = concat!(
            "{\"display\":\"/model\",\"timestamp\":1,\"workspace\":\"/w\",\"type\":\"slash_command\"}\n",
            "{\"display\":\"/usage\",\"timestamp\":2,\"workspace\":\"/w\",\"conversationId\":\"c1\"}\n",
            "{\"display\":\"build the game\",\"timestamp\":3,\"workspace\":\"/w/\",\"conversationId\":\"c1\"}\n",
            "{\"display\":\"other\",\"timestamp\":4,\"workspace\":\"/other\",\"conversationId\":\"c2\"}\n"
        );
        let v = parse_agy_history(text, "/w");
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].title.as_str(), v[0].updated), ("build the game", 3));
    }
}
