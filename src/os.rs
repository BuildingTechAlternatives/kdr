//! The few places where Linux/macOS and Windows differ: home and config folders,
//! finding programs, and how a terminal tab starts its shell.

use portable_pty::CommandBuilder;
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }))
}

/// `~/.config/kdr` (Linux/macOS, or $XDG_CONFIG_HOME) · `%APPDATA%\kdr` (Windows).
pub fn config_dir() -> PathBuf {
    if cfg!(windows) {
        if let Some(app) = std::env::var_os("APPDATA") {
            return PathBuf::from(app).join("kdr");
        }
    }
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"))
        .join("kdr")
}

/// Folders searched for agent programs: PATH plus the usual per-user install places,
/// so tools installed after this terminal opened are still found.
fn search_dirs() -> Vec<PathBuf> {
    let h = home();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for extra in [".local/bin", ".bun/bin", ".opencode/bin", ".npm-global/bin", ".cargo/bin", ".deno/bin"] {
        dirs.push(h.join(extra));
    }
    if cfg!(windows) {
        if let Some(app) = std::env::var_os("APPDATA") { dirs.push(PathBuf::from(app).join("npm")); }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(&local).join("Microsoft").join("WinGet").join("Links"));
            dirs.push(PathBuf::from(&local).join("Programs"));
        }
    } else {
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| !d.as_os_str().is_empty() && seen.insert(d.clone()));
    dirs
}

/// Find a program the way a shell would (PATHEXT on Windows: .exe, .cmd, .bat, .ps1 …).
pub fn which(cmd: &str) -> Option<PathBuf> {
    let exts: Vec<String> = if cfg!(windows) {
        let mut v: Vec<String> = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';').map(|e| e.to_ascii_lowercase()).collect();
        v.push(".ps1".into());
        v.insert(0, String::new());
        v
    } else {
        vec![String::new()]
    };
    let try_file = |p: &Path| -> Option<PathBuf> {
        for e in &exts {
            let f = if e.is_empty() { p.to_path_buf() } else { PathBuf::from(format!("{}{}", p.display(), e)) };
            if f.is_file() && is_executable(&f) {
                return Some(f);
            }
        }
        None
    };
    if cmd.contains('/') || cmd.contains('\\') {
        return try_file(Path::new(cmd));
    }
    search_dirs().iter().find_map(|d| try_file(&d.join(cmd)))
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}
#[cfg(not(unix))]
fn is_executable(_p: &Path) -> bool {
    true
}

pub fn shell_name() -> String {
    if cfg!(windows) {
        if which("pwsh").is_some() { "pwsh".into() } else { "powershell".into() }
    } else {
        std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/bash".into())
    }
}

/// The command a tab runs. `line` empty = a plain interactive shell. Otherwise the line
/// runs inside the user's shell and, when it ends (Ctrl+C, /exit), that shell stays open
/// in the same folder so `cd` and friends keep working.
pub fn shell_command(line: &str) -> CommandBuilder {
    let shell = shell_name();
    let mut cmd = CommandBuilder::new(&shell);
    if cfg!(windows) {
        cmd.arg("-NoLogo");
        if !line.trim().is_empty() {
            cmd.args(["-NoExit", "-Command", line]);
        }
    } else if line.trim().is_empty() {
        cmd.arg("-l");
    } else {
        // the INT trap keeps the interactive shell from abandoning the rest of the line on Ctrl+C
        cmd.args(["-l", "-i", "-c", &format!("trap : INT; {line}; trap - INT; exec {shell} -l")]);
    }
    cmd
}

/// Does this screen line look like an empty shell prompt? (Windows has no process
/// groups to ask, so the prompt is the signal there.)
pub fn is_prompt_line(line: &str) -> bool {
    let l = line.trim_end();
    (l.starts_with("PS ") && l.ends_with('>')) || l.ends_with('$') || l.ends_with('#') || l.ends_with('%') || l.ends_with('❯') || l.ends_with('>')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_and_prompts() {
        #[cfg(unix)]
        assert!(which("sh").is_some());
        assert!(which("definitely-not-a-program-ink").is_none());
        assert!(is_prompt_line("PS C:\\Users\\me> "));
        assert!(is_prompt_line("me@box:~/x$ "));
        assert!(!is_prompt_line("Working on it…"));
    }
}
