# kdr — every coding agent, side by side

`kdr` (say *"coder"*) runs your coding agents next to each other in one terminal:
Claude Code, Codex, Antigravity, OpenCode, Command Code, Gemini CLI, Copilot CLI, Qwen Code,
Cursor Agent, Amp, Crush, Aider, Goose, or any CLI of your own.

Workspaces, split terminals with drag & drop, one command line, themes, and `/resume` across
every agent. The agents run unmodified in real terminals underneath. One small native binary
for Linux, macOS and Windows.

## Install

The quickest way on each system:

```bash
curl -fsSL https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh | sh   # Linux, macOS
```

```powershell
irm https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.ps1 | iex          # Windows
```

Then run `kdr`. Install the agents you use separately. `kdr agents` shows which ones it finds.

### Every way to install

**Shell script (Linux, macOS).** Downloads the release binary, checks its SHA-256 and puts it in
`~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh | sh
curl -fsSL https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh | bash
wget -qO- https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh | sh
sh -c "$(curl -fsSL https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh)"

# into another folder, e.g. system-wide:
curl -fsSL https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh | KDR_BIN_DIR=/usr/local/bin sudo -E sh
# a specific version:
curl -fsSL https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.sh | KDR_VERSION=0.3.0 sh
```

**npm and friends (any OS with Node 18+).** The package fetches the native binary for your
machine:

```bash
npm install -g @btalabs/kdr
pnpm add -g @btalabs/kdr
yarn global add @btalabs/kdr
bun add -g @btalabs/kdr
npx @btalabs/kdr          # run once without installing
bunx @btalabs/kdr
```

**Homebrew (macOS, Linux):**

```bash
brew install BuildingTechAlternatives/tap/kdr
# or
brew tap BuildingTechAlternatives/tap && brew install kdr
```

**Windows PowerShell.** Installs to `%LOCALAPPDATA%\Programs\kdr` and adds it to your PATH:

```powershell
irm https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.ps1 | iex
# a specific version:
$env:KDR_VERSION = '0.3.0'; irm https://raw.githubusercontent.com/BuildingTechAlternatives/kdr/main/install.ps1 | iex
```

**Plain binary download (no installer).** Pick your file from
[Releases](https://github.com/BuildingTechAlternatives/kdr/releases/latest). The names are `kdr-linux-x86_64`,
`kdr-linux-aarch64`, `kdr-darwin-arm64`, `kdr-darwin-x86_64`, `kdr-windows-x86_64.exe` and
`kdr-windows-aarch64.exe`.

```bash
# Linux x86_64 (use kdr-linux-aarch64 on ARM)
curl -fL https://github.com/BuildingTechAlternatives/kdr/releases/latest/download/kdr-linux-x86_64 -o kdr
chmod +x kdr && sudo mv kdr /usr/local/bin/

# macOS Apple silicon (kdr-darwin-x86_64 on Intel)
curl -fL https://github.com/BuildingTechAlternatives/kdr/releases/latest/download/kdr-darwin-arm64 -o kdr
chmod +x kdr && sudo mv kdr /usr/local/bin/

# the same with wget
wget -O kdr https://github.com/BuildingTechAlternatives/kdr/releases/latest/download/kdr-linux-x86_64

# check the download (optional)
curl -fsSL https://github.com/BuildingTechAlternatives/kdr/releases/latest/download/SHA256SUMS | grep kdr-linux-x86_64
sha256sum kdr
```

```powershell
Invoke-WebRequest https://github.com/BuildingTechAlternatives/kdr/releases/latest/download/kdr-windows-x86_64.exe -OutFile kdr.exe
```

**With the GitHub CLI:**

```bash
gh release download --repo BuildingTechAlternatives/kdr --pattern 'kdr-linux-x86_64' --output kdr && chmod +x kdr
```

**From source (needs Rust, <https://rustup.rs>):**

```bash
cargo install --git https://github.com/BuildingTechAlternatives/kdr --locked
# or
git clone https://github.com/BuildingTechAlternatives/kdr && cd kdr && cargo build --release --locked
./target/release/kdr
```

### Update and uninstall

| Installed with | Update | Uninstall |
| --- | --- | --- |
| install.sh | run the same command again | `rm ~/.local/bin/kdr` |
| npm | `npm update -g @btalabs/kdr` | `npm uninstall -g @btalabs/kdr` |
| Homebrew | `brew upgrade kdr` | `brew uninstall kdr` |
| PowerShell | run the same command again | delete `%LOCALAPPDATA%\Programs\kdr` |
| cargo | `cargo install --git https://github.com/BuildingTechAlternatives/kdr --locked --force` | `cargo uninstall kdr` |

Your settings are in `~/.config/kdr/` (`%APPDATA%\kdr\` on Windows). Delete that folder too for
a clean start.

## Use

- **⌂ home** is always the first workspace. It shows the start screen with its input, so you can
  launch anything from anywhere (`alt+h`).
- **+ terminal** (or Enter at home, `alt+n`): pick an agent and it opens next to the others.
  More than three side by side become a grid.
- **Workspaces**: tabs at the top and in the sidebar (`≡`), each with its own terminals.
- **⚡ bypass**: one click and it turns yellow. New agents then start with their
  skip/bypass-permissions flag. Click again and it goes grey.
- **Status**: blue = working, **orange = asking you something**, green = idle.
  Everything waiting for you is listed under **NEEDS YOU** (`alt+a` jumps there).
- **Mouse**: drag a terminal's title onto another terminal to split it (edges) or swap (centre),
  or drop it onto a workspace to move it. Drag gaps to resize, `⇅ ⇄` turn a pair, `⤢` zooms.
- **Command line** (`ctrl+q`): `new claude` · `right codex` · `down agy` · `swap 2` · `home` ·
  `resume` · `theme nord` (live preview) · `skip` · `add <name> <command>` · `quit`.
  Quick words work too: `cc`, `cx --model …`, `cd ~/web agy`, `npm run dev`.

From the shell: `kdr claude codex` (tiled), `kdr claude:2 shell`, `kdr -t frost`,
`kdr -C ~/project`, `kdr agents`, `kdr themes`.
Settings live in `~/.config/kdr/config.json` (`%APPDATA%\kdr\config.json` on Windows).

## License

**Free for personal and other non-commercial use** under the
[PolyForm Noncommercial License 1.0.0](LICENSE). Commercial use needs a separate licence.
Contact BTA Labs at <https://btalabs.dev>.

Built in Rust on [ratatui](https://ratatui.rs), [portable-pty](https://github.com/wezterm/wezterm)
and [vt100](https://crates.io/crates/vt100). Third-party licences are in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

© 2026 BTA Labs
