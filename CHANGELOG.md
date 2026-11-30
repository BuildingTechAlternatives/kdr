# Changelog

## 0.3.0

- **Comes back as you left it.** Quit kdr (ctrl+q, `quit`, or close the window) and the next
  start reopens every workspace, its split layout, the focused terminal, and each agent's
  conversation. Claude Code resumes the exact session. Codex, Antigravity, OpenCode and Command
  Code are matched from their own history. Shells reopen in the folder they were in.
  `kdr --fresh` starts empty. A crash never overwrites what was saved.
- **ϟ auto / ask** replaces ⚡. Terminals drew ⚡ as a colour emoji, so it could never turn grey.
  The new text bolt is always visible: yellow `ϟ auto` when new agents skip permission prompts,
  grey `ϟ ask` when they ask. Agents running in auto mode show a small yellow ϟ in their title
  and in the sidebar.
- Clearer sidebar: no divider line, and "needs you" or "exited" sits next to each terminal.

## 0.2.0

The first public release of kdr: every coding agent, side by side, in one terminal.

- **⌂ home**: a permanent first workspace with the start screen and its input. It's always one
  click away (or `alt+h`, or `home` on the command line), whatever else is open.
- **⚡ bypass switch**: always visible in the top bar. Click it and it turns yellow, so new agents
  start with their skip/bypass-permissions flag. Click again and it turns grey and agents ask
  before acting.
- Workspaces, split terminals with drag & drop, NEEDS YOU list, `/resume` across Claude Code,
  Codex, Antigravity, OpenCode, Command Code, Gemini CLI, Copilot CLI, Qwen Code, Cursor Agent,
  Amp, Crush, Aider and Goose, plus your own CLIs.
- Themes: kdr, frost, sage, ember, mono, and the classics (Tokyo Night, Catppuccin, Rosé Pine,
  Gruvbox, Nord).
- Native binaries for Linux, macOS and Windows (x86_64 and arm64). Install with npm, Homebrew,
  curl or PowerShell.
