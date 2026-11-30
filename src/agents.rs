//! The coding agents kdr can start, resume and run without approvals:
//! the built-ins, plus your own CLIs from the config.

use crate::config::CustomCli;
use crate::os;
use ratatui::style::Color;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    /// Id shared with the desktop app and the session history (`history.rs`).
    pub id: String,
    pub name: String,
    /// Program to run; empty for a plain shell.
    pub cmd: String,
    /// Extra arguments always passed.
    pub args: String,
    /// Words that open this agent from the command line. The first is the short name.
    pub aliases: Vec<String>,
    /// The CLI's own "don't ask for permission" flag.
    pub skip: Option<String>,
    pub glyph: String,
    pub color: Color,
    /// Who makes it (shown in the picker).
    pub vendor: String,
    pub custom: bool,
}

const fn c(h: u32) -> Color {
    Color::Rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

fn builtin(id: &str, name: &str, cmd: &str, aliases: &[&str], skip: Option<&str>, glyph: &str, color: Color, vendor: &str) -> Agent {
    Agent {
        id: id.into(), name: name.into(), cmd: cmd.into(), args: String::new(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        skip: skip.map(str::to_string), glyph: glyph.into(), color, vendor: vendor.into(), custom: false,
    }
}

pub fn builtins() -> Vec<Agent> {
    vec![
        builtin("claude", "Claude Code", "claude", &["cc", "claude", "cl"], Some("--dangerously-skip-permissions"), "✳", c(0xd97757), "Anthropic"),
        builtin("codex", "Codex", "codex", &["cx", "codex"], Some("--dangerously-bypass-approvals-and-sandbox"), "◎", c(0x7dd3c0), "OpenAI"),
        builtin("antigravity", "Antigravity", "agy", &["agy", "ag", "antigravity"], Some("--dangerously-skip-permissions"), "▲", c(0x6f9dff), "Google"),
        builtin("opencode", "OpenCode", "opencode", &["oc", "opencode"], Some("--auto"), "▣", c(0x54cda0), "sst"),
        builtin("commandcode", "Command Code", "commandcode", &["cmd", "commandcode"], Some("--yolo"), "⌘", c(0xecb248), "Command Code"),
        builtin("gemini", "Gemini CLI", "gemini", &["gem", "gemini"], Some("--yolo"), "✦", c(0x6aa2ff), "Google"),
        builtin("copilot", "Copilot CLI", "copilot", &["cop", "copilot"], Some("--allow-all-tools"), "⬡", c(0xc9a7ff), "GitHub"),
        builtin("qwen", "Qwen Code", "qwen", &["qw", "qwen"], Some("--yolo"), "◆", c(0x8b7bff), "Alibaba"),
        builtin("cursor", "Cursor Agent", "cursor-agent", &["cur", "cursor"], Some("--force"), "▸", c(0xe6e6e6), "Cursor"),
        builtin("amp", "Amp", "amp", &["amp"], Some("--dangerously-allow-all"), "◉", c(0xf2b84b), "Sourcegraph"),
        builtin("crush", "Crush", "crush", &["crush"], Some("--yolo"), "◍", c(0xff7ab6), "Charm"),
        builtin("aider", "Aider", "aider", &["aider"], Some("--yes-always"), "◈", c(0x5fd38d), "aider.chat"),
        builtin("goose", "Goose", "goose", &["goose"], None, "◇", c(0xc8c8be), "Block"),
        builtin("shell", "Terminal", "", &["sh", "shell", "term", "t"], None, "❯", c(0xaeaba5), "your shell"),
    ]
}

/// Built-ins, then your own CLIs (same id replaces a built-in).
pub fn registry(custom: &[CustomCli]) -> Vec<Agent> {
    let mut list = builtins();
    let palette = [c(0xf5a97f), c(0x8bd5ca), c(0xc6a0f6), c(0xeed49f), c(0x91d7e3), c(0xf0c6c6)];
    for (i, cc) in custom.iter().enumerate() {
        if cc.command.trim().is_empty() { continue; }
        let id = slug(if cc.id.is_empty() { &cc.name } else { &cc.id });
        let (program, args) = cc.command.trim().split_once(' ').map(|(p, a)| (p.to_string(), a.to_string())).unwrap_or((cc.command.trim().to_string(), String::new()));
        let mut aliases = vec![id.clone()];
        aliases.extend(cc.aliases.iter().map(|a| a.to_lowercase()));
        let agent = Agent {
            id: id.clone(), name: if cc.name.is_empty() { id.clone() } else { cc.name.clone() },
            cmd: program, args, aliases,
            skip: cc.skip.clone().filter(|s| !s.is_empty()),
            glyph: cc.icon.clone().filter(|g| !g.is_empty()).unwrap_or_else(|| "◆".into()),
            color: cc.color.as_deref().and_then(crate::theme::parse_hex).unwrap_or(palette[i % palette.len()]),
            vendor: "your CLI".into(), custom: true,
        };
        match list.iter().position(|a| a.id == agent.id) {
            Some(p) => list[p] = agent,
            None => { let shell_at = list.len() - 1; list.insert(shell_at, agent) }
        }
    }
    list
}

pub fn slug(s: &str) -> String {
    let out: String = s.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    out.trim_matches('-').to_string()
}

pub fn find<'a>(list: &'a [Agent], word: &str) -> Option<&'a Agent> {
    let w = word.to_ascii_lowercase();
    list.iter().find(|a| a.aliases.iter().any(|al| *al == w) || a.id == w)
}

pub fn by_id<'a>(list: &'a [Agent], id: &str) -> Option<&'a Agent> {
    list.iter().find(|a| a.id == id)
}

pub fn shell(list: &[Agent]) -> Agent {
    by_id(list, "shell").cloned().unwrap_or_else(|| builtins().pop().expect("shell"))
}

impl Agent {
    pub fn short(&self) -> &str {
        self.aliases.first().map(String::as_str).unwrap_or(&self.id)
    }

    pub fn is_shell(&self) -> bool {
        self.cmd.is_empty()
    }

    /// Full command line for a new conversation (or a resumed one).
    pub fn command(&self, extra: &str, skip: bool, resume: Option<&str>) -> String {
        if self.is_shell() {
            return extra.trim().to_string();
        }
        let mut line = match resume.and_then(|id| resume_command(&self.id, id)) {
            Some(l) => l,
            None => self.cmd.clone(),
        };
        if skip {
            if let Some(flag) = &self.skip {
                // the flag goes right after the program name, before any subcommand arguments
                let (program, rest) = line.split_once(' ').map(|(p, r)| (p.to_string(), format!(" {r}"))).unwrap_or((line.clone(), String::new()));
                line = format!("{program} {flag}{rest}");
            }
        }
        for part in [self.args.trim(), extra.trim()] {
            if !part.is_empty() {
                line.push(' ');
                line.push_str(part);
            }
        }
        line
    }
}

/// Command that resumes a conversation by id (same table as the desktop app).
pub fn resume_command(agent: &str, id: &str) -> Option<String> {
    let safe = !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || "_.:-".contains(c));
    if !safe {
        return None;
    }
    Some(match agent {
        "claude" => format!("claude --resume {id}"),
        "codex" => format!("codex resume {id}"),
        "antigravity" => format!("agy --conversation {id}"),
        "opencode" => format!("opencode --session {id}"),
        "commandcode" => format!("commandcode --resume {id}"),
        _ => return None,
    })
}

/// Which agent programs exist (searched like a shell would, on Linux, macOS and Windows).
pub fn detect(list: &[Agent]) -> HashSet<String> {
    list.iter().filter(|a| a.is_shell() || os::which(&a.cmd).is_some()).map(|a| a.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_commands_and_custom_clis() {
        let list = registry(&[CustomCli { name: "My Bot".into(), command: "mybot --fast".into(), ..Default::default() }]);
        assert_eq!(find(&list, "cc").unwrap().id, "claude");
        assert_eq!(find(&list, "CX").unwrap().id, "codex");
        let claude = find(&list, "claude").unwrap();
        assert_eq!(claude.command("", true, None), "claude --dangerously-skip-permissions");
        assert_eq!(find(&list, "codex").unwrap().command("", true, Some("abc-1")),
            "codex --dangerously-bypass-approvals-and-sandbox resume abc-1");
        let mine = find(&list, "my-bot").unwrap();
        assert!(mine.custom);
        assert_eq!(mine.command("x", false, None), "mybot --fast x");
        assert_eq!(list.last().unwrap().id, "shell");
        assert!(resume_command("claude", "bad id;rm").is_none());
    }
}
