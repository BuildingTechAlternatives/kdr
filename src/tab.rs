//! One tab = one PTY with an agent (or a shell) and its parsed screen.
//!
//! Agents run as a job of the user's login shell: when the agent quits (Ctrl+C, /exit) the tab drops into a normal shell
//! in the same folder.

use crate::agents::Agent;
use crate::os;
use portable_pty::{native_pty_system, Child, MasterPty, PtySize};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub enum Msg {
    Output(u64, Vec<u8>),
    Exit(u64),
    /// Past sessions read in the background (`wide` = all recent folders).
    Sessions(Vec<crate::history::Entry>, bool),
    /// Agent programs found on PATH.
    Detected(std::collections::HashSet<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Starting,
    Working,
    Waiting,
    Idle,
    Exited,
}

pub struct Tab {
    pub id: u64,
    pub agent: Agent,
    pub cwd: PathBuf,
    /// What was started, so the tab can be restarted.
    pub line: String,
    pub parser: vt100::Parser,
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
    pub opened: Instant,
    /// wall clock when it started (ms), to match it with the agent's saved conversations
    pub started: u64,
    /// the conversation it was started with (resumed, or given up front)
    pub session: Option<String>,
    /// started with its bypass-permissions flag
    pub skip: bool,
    pub last_output: Instant,
    last_input: Instant,
    pub exited: bool,
    pub size: (u16, u16),
    pub unseen: bool,
    waiting_cache: (Instant, bool),
    /// answer "do you trust this folder?" for this agent
    pub auto_trust: bool,
    trusted_at: Option<Instant>,
    trust_checked: Instant,
    trust_visible: bool,
}

/// How agents ask whether a folder may be trusted (Claude Code, Codex, Gemini, …).
const TRUST: &[&str] = &["trust the files in this folder", "trust this folder", "trust the contents of this directory",
    "trust this directory", "trust this workspace", "trust the contents of this folder", "do you trust"];

impl Tab {
    pub fn spawn(id: u64, agent: Agent, cwd: PathBuf, line: String, rows: u16, cols: u16, tx: Sender<Msg>, auto_trust: bool) -> Result<Tab, String> {
        let (rows, cols) = (rows.max(2), cols.max(10));
        let pair = native_pty_system()
            .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| format!("Could not open a terminal: {e}"))?;
        let shell = os::shell_name();
        let mut cmd = os::shell_command(&line);
        cmd.cwd(&cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TERM_PROGRAM", "kdr");
        cmd.env_remove("CLAUDECODE");
        let child = pair.slave.spawn_command(cmd).map_err(|e| format!("Could not start {shell}: {e}"))?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        std::thread::Builder::new()
            .name(format!("ink-pty-{id}"))
            .spawn(move || {
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.send(Msg::Output(id, buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = tx.send(Msg::Exit(id));
            })
            .map_err(|e| e.to_string())?;
        let now = Instant::now();
        let trust = auto_trust && !agent.is_shell() && !agent_is_shell(&line);
        Ok(Tab {
            id, agent, cwd, line,
            parser: vt100::Parser::new(rows, cols, 4000),
            master: pair.master, writer, child,
            opened: now, started: crate::session::now_ms(), session: None, skip: false, last_output: now, last_input: now - Duration::from_secs(5),
            exited: false, size: (rows, cols), unseen: false,
            waiting_cache: (now - Duration::from_secs(5), false),
            auto_trust: trust,
            trusted_at: None, trust_checked: now - Duration::from_secs(5), trust_visible: false,
        })
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        self.last_output = Instant::now();
        self.check_trust();
    }

    /// While an agent starts, confirm its folder-trust question (the default answer is "yes").
    fn check_trust(&mut self) {
        if !self.auto_trust || self.opened.elapsed() > Duration::from_secs(120) {
            self.trust_visible = false;
            return;
        }
        let now = Instant::now();
        if now.duration_since(self.trust_checked) < Duration::from_millis(120) {
            return;
        }
        self.trust_checked = now;
        let text = self.parser.screen().contents().to_lowercase();
        self.trust_visible = TRUST.iter().any(|t| text.contains(t));
        let answered_recently = self.trusted_at.is_some_and(|t| t.elapsed() < Duration::from_millis(900));
        if self.trust_visible && !answered_recently {
            self.trusted_at = Some(now);
            let _ = self.writer.write_all(b"\r");
            let _ = self.writer.flush();
        }
    }

    /// Hide the pane while the trust question is being answered, so it never flashes up.
    pub fn masked(&self) -> bool {
        self.auto_trust && (self.trust_visible || self.trusted_at.is_some_and(|t| t.elapsed() < Duration::from_millis(500)))
    }

    pub fn write(&mut self, bytes: &[u8]) {
        if self.exited {
            return;
        }
        self.last_input = Instant::now();
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
        if self.parser.screen().scrollback() > 0 {
            self.parser.set_scrollback(0);
        }
    }

    pub fn paste(&mut self, text: &str) {
        let bracketed = self.parser.screen().bracketed_paste();
        let mut bytes = Vec::with_capacity(text.len() + 12);
        if bracketed { bytes.extend_from_slice(b"\x1b[200~"); }
        bytes.extend_from_slice(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
        if bracketed { bytes.extend_from_slice(b"\x1b[201~"); }
        self.write(&bytes);
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(10));
        if self.size == (rows, cols) {
            return;
        }
        self.size = (rows, cols);
        self.parser.set_size(rows, cols);
        let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
    }

    pub fn scroll(&mut self, delta: isize) {
        let now = self.parser.screen().scrollback() as isize;
        self.parser.set_scrollback((now + delta).max(0) as usize);
    }

    pub fn title(&self) -> String {
        let t = self.parser.screen().title().trim();
        let t = t.trim_start_matches(|c: char| !c.is_alphanumeric());
        t.chars().take(40).collect()
    }

    /// Yellow while output flows, red when the agent asks something, green when it rests.
    pub fn status(&mut self) -> Status {
        if self.exited {
            return Status::Exited;
        }
        let now = Instant::now();
        if now.duration_since(self.opened) < Duration::from_millis(900) && self.last_output <= self.opened + Duration::from_millis(50) {
            return Status::Starting;
        }
        // output right after a keystroke is just the echo
        let recent = now.duration_since(self.last_output) < Duration::from_millis(1200)
            && self.last_output.duration_since(self.last_input) > Duration::from_millis(250);
        if !self.agent.is_shell() && self.waiting(now) {
            return Status::Waiting;
        }
        if recent { Status::Working } else { Status::Idle }
    }

    fn waiting(&mut self, now: Instant) -> bool {
        if now.duration_since(self.waiting_cache.0) < Duration::from_millis(400) {
            return self.waiting_cache.1;
        }
        // agents ask right where they wait for the answer: look at the lines around the cursor
        let screen = self.parser.screen();
        let (_, cols) = screen.size();
        let (crow, _) = screen.cursor_position();
        let from = crow.saturating_sub(12) as usize;
        let lines: Vec<String> = screen.rows(0, cols).skip(from).take(crow as usize - from + 3).collect();
        let text = lines.join("\n").to_lowercase();
        let asks = ["do you want", "would you like to", "allow ", "approve", "proceed?", "(y/n)", "[y/n]", "❯ 1. yes", "› 1. yes", "1. yes"]
            .iter().any(|p| text.contains(p));
        self.waiting_cache = (now, asks);
        asks
    }

    /// True while the pane's own shell is in the foreground (no agent or command running).
    pub fn at_shell(&self) -> bool {
        if self.exited {
            return true;
        }
        #[cfg(unix)]
        {
            let leader = self.master.process_group_leader();
            return match (leader, self.child.process_id()) {
                (Some(l), Some(pid)) => l as u32 == pid,
                _ => false,
            };
        }
        // Windows has no process groups to ask: an idle prompt on the cursor line is the signal
        #[allow(unreachable_code)]
        {
            let screen = self.parser.screen();
            let (row, col) = screen.cursor_position();
            let line: String = screen.rows(0, screen.size().1).nth(row as usize).unwrap_or_default();
            let before: String = line.chars().take(col as usize).collect();
            line.trim_end().chars().count() <= col as usize && os::is_prompt_line(&before)
        }
    }

    /// Where the pane's shell is now (it may have `cd`'d since it started). Linux only.
    pub fn live_cwd(&self) -> Option<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            let pid = self.child.process_id()?;
            return std::fs::read_link(format!("/proc/{pid}/cwd")).ok().filter(|p| p.is_dir());
        }
        #[allow(unreachable_code)]
        None
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Bytes a terminal would send for a key press.
pub fn encode_key(key: &ratatui::crossterm::event::KeyEvent, app_cursor: bool) -> Vec<u8> {
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let modcode = 1 + (shift as u8) + 2 * (alt as u8) + 4 * (ctrl as u8);
    let csi = |final_: &str, plain_ss3: bool| -> Vec<u8> {
        if modcode > 1 {
            format!("\x1b[1;{modcode}{final_}").into_bytes()
        } else if plain_ss3 && app_cursor {
            format!("\x1bO{final_}").into_bytes()
        } else {
            format!("\x1b[{final_}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modcode > 1 { format!("\x1b[{n};{modcode}~").into_bytes() } else { format!("\x1b[{n}~").into_bytes() }
    };
    let mut out = match key.code {
        KeyCode::Char(c) => {
            if ctrl {
                let b = match c.to_ascii_lowercase() {
                    c @ 'a'..='z' => (c as u8) - b'a' + 1,
                    ' ' | '@' | '2' => 0,
                    '[' | '3' => 27,
                    '\\' | '4' => 28,
                    ']' | '5' => 29,
                    '^' | '6' => 30,
                    '_' | '-' | '7' => 31,
                    '8' | '?' => 127,
                    other => other as u8,
                };
                vec![b]
            } else {
                c.to_string().into_bytes()
            }
        }
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => if ctrl { vec![8] } else { vec![127] },
        KeyCode::Esc => vec![27],
        KeyCode::Up => csi("A", true),
        KeyCode::Down => csi("B", true),
        KeyCode::Right => csi("C", true),
        KeyCode::Left => csi("D", true),
        KeyCode::Home => csi("H", true),
        KeyCode::End => csi("F", true),
        KeyCode::Insert => tilde(2),
        KeyCode::Delete => tilde(3),
        KeyCode::PageUp => tilde(5),
        KeyCode::PageDown => tilde(6),
        KeyCode::F(n) => match n {
            1 => csi("P", true), 2 => csi("Q", true), 3 => csi("R", true), 4 => csi("S", true),
            5 => tilde(15), 6 => tilde(17), 7 => tilde(18), 8 => tilde(19), 9 => tilde(20),
            10 => tilde(21), 11 => tilde(23), 12 => tilde(24), _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    // Alt+<char> is ESC followed by the char (modified special keys already carry Alt)
    if alt && matches!(key.code, KeyCode::Char(_) | KeyCode::Enter | KeyCode::Backspace) && !out.is_empty() {
        out.insert(0, 27);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[test]
    fn keys_encode_like_a_terminal() {
        let k = |c, m| encode_key(&KeyEvent::new(c, m), false);
        assert_eq!(k(KeyCode::Char('c'), KeyModifiers::CONTROL), vec![3]);
        assert_eq!(k(KeyCode::Up, KeyModifiers::NONE), b"\x1b[A");
        assert_eq!(encode_key(&KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), true), b"\x1bOA");
        assert_eq!(k(KeyCode::Right, KeyModifiers::CONTROL), b"\x1b[1;5C");
        assert_eq!(k(KeyCode::Char('b'), KeyModifiers::ALT), b"\x1bb");
        assert_eq!(k(KeyCode::BackTab, KeyModifiers::SHIFT), b"\x1b[Z");
    }
}

fn agent_is_shell(line: &str) -> bool {
    line.trim().is_empty()
}
