//! `kdr` — every coding agent side by side in one terminal (BTA Labs).
//! Workspaces, split terminals with drag & drop, one command line, themes, and
//! /resume across agents. Runs natively on Linux, macOS and Windows.
//!
//!   kdr                     start screen (first run: choose a look)
//!   kdr claude codex        start agents side by side   ·   kdr claude:2 shell
//!   kdr cc · kdr cd ~/x agy any command line works
//!   kdr agents | themes     what's installed · available themes
//!
//! Built on ratatui, portable-pty (WezTerm) and vt100; ideas and themes from ade (MIT).
//! The agents themselves run unmodified.

mod agents;
mod app;
mod art;
mod cmd;
mod config;
mod layout;
mod os;
mod session;
mod tab;
mod theme;
mod ui;

// Past sessions of every agent, for /resume.
#[allow(dead_code)]
mod history;
#[allow(dead_code)]
mod profiles;
#[allow(dead_code)]
mod stamp;

use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event};
use ratatui::crossterm::execute;
use std::io::{stdout, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

fn help() -> String {
    format!("\n  ◆ kdr {}  — every coding agent, side by side\n
  usage
    kdr                       start screen (first run: choose a look)
    kdr claude codex          start agents side by side
    kdr claude:2 shell        two Claude Code terminals and a shell
    kdr cc · kdr cd ~/x agy   any command line works
    kdr agents                which agents are installed
    kdr themes                available themes

  options
    -t, --theme <name>        colour theme for this run
    -C, --cwd <dir>           folder for the agents
    --fresh                   start empty (kdr normally reopens what you left open)
    --no-intro                skip the start animation
    -h, --help · -V, --version

  inside
    + terminal / enter        choose an agent
    ctrl+q                    command line (new · right · down · swap · theme · add …)
    drag a title              split · swap · move to another workspace
    ctrl+c                    stops an agent → closes an empty terminal → leaves kdr

  config: {}\n", env!("CARGO_PKG_VERSION"), config::path().display())
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}", help());
        return;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("kdr {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let mut cfg = config::Config::load();
    let list = agents::registry(&cfg.custom);
    match args.first().map(String::as_str) {
        Some("agents") => return list_agents(&list),
        Some("themes") => return list_themes(&cfg.theme),
        _ => {}
    }
    let mut cwd = std::env::current_dir().map(cmd::clean).unwrap_or_else(|_| os::home());
    let mut no_intro = false;
    let mut fresh = false;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--no-intro" => no_intro = true,
            "--fresh" => fresh = true,
            "-t" | "--theme" => {
                i += 1;
                let name = args.get(i).cloned().unwrap_or_default();
                if !theme::all().iter().any(|t| t.name == name) {
                    fail(&format!("Unknown theme \"{name}\". Try: {}", theme::all().iter().map(|t| t.name).collect::<Vec<_>>().join(", ")));
                }
                cfg.theme = name;
            }
            "-C" | "--cwd" => {
                i += 1;
                let dir = cmd::expand_home(args.get(i).map(String::as_str).unwrap_or(""));
                if !dir.is_dir() { fail(&format!("Not a folder: {}", dir.display())); }
                cwd = cmd::clean(dir.canonicalize().unwrap_or(dir));
            }
            _ => rest.push(args[i].clone()),
        }
        i += 1;
    }
    args = rest;
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        fail("kdr needs an interactive terminal.");
    }

    // `kdr claude codex` / `kdr claude:2 shell`: agents tiled; anything else is one command line
    let mut picks: Vec<(agents::Agent, usize)> = Vec::new();
    for a in &args {
        let (word, n) = a.split_once(':').map(|(w, n)| (w, n.parse().unwrap_or(1))).unwrap_or((a.as_str(), 1));
        match agents::find(&list, word) {
            Some(agent) => picks.push((agent.clone(), n.clamp(1, 9))),
            None => { picks.clear(); break; }
        }
    }
    let line = if picks.is_empty() { args.join(" ") } else { String::new() };
    let intro = cfg.intro && !no_intro && args.is_empty();

    let (tx, rx) = mpsc::channel();
    let mut app = app::App::new(tx, cwd, cfg, intro);

    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGHUP] {
        let _ = signal_hook::flag::register(sig, stop.clone());
    }

    let mut terminal = ratatui::init();
    let _ = execute!(stdout(), EnableBracketedPaste, EnableMouseCapture);
    // start from a truly empty screen, whatever an earlier program left behind
    let _ = terminal.clear();
    let size = terminal.size().unwrap_or_default();
    app.fit(ratatui::layout::Rect::new(0, 1, size.width, size.height.saturating_sub(2)));
    // reopen what was open when you last quit: workspaces, layout, conversations
    let saved = if fresh { None } else { session::load() };
    if let Some(saved) = saved.filter(|s| s.terminals() > 0) {
        let n = app.restore(saved);
        if n > 0 {
            let ws = app.spaces.len();
            app.say(format!("Restored {n} terminal{} in {ws} workspace{} · kdr --fresh starts empty", if n == 1 { "" } else { "s" }, if ws == 1 { "" } else { "s" }), false);
            if !picks.is_empty() || !line.is_empty() { app.new_session(); }
        }
    }
    for (agent, n) in picks {
        for _ in 0..n {
            app.exec(agent.short());
        }
    }
    if !line.is_empty() {
        app.exec(&line);
    }

    let result = run(&mut terminal, &mut app, &rx, &stop);
    // you closed kdr: remember exactly what was open (a crash never gets here)
    if result.is_ok() {
        session::save(&app.snapshot());
    }

    let _ = write!(stdout(), "\x1b]22;default\x07");
    let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    app.cfg.save();
    if let Err(e) = result {
        eprintln!("kdr: {e}");
        std::process::exit(1);
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("✕ {msg}");
    std::process::exit(1);
}

fn list_agents(list: &[agents::Agent]) {
    println!();
    for a in list {
        let found = if a.is_shell() { Some(std::path::PathBuf::from(os::shell_name())) } else { os::which(&a.cmd) };
        let (mark, place) = match &found {
            Some(p) => ("\x1b[32m●\x1b[0m", format!("\x1b[2m{}\x1b[0m", p.display())),
            None => ("\x1b[2m○\x1b[0m", "\x1b[31mnot installed\x1b[0m".into()),
        };
        println!("  {mark} {:<6} {:<14} {place}", a.short(), a.name);
    }
    println!("\n  \x1b[2mAdd your own: kdr → + add your own CLI, or `add <name> <command>`\x1b[0m\n");
}

fn list_themes(current: &str) {
    println!();
    for t in theme::all() {
        let dot = |c: ratatui::style::Color| match c {
            ratatui::style::Color::Rgb(r, g, b) => format!("\x1b[38;2;{r};{g};{b}m●\x1b[0m"),
            _ => "●".into(),
        };
        let sw: String = [t.accent, t.working, t.success, t.warning, t.error].into_iter().map(dot).collect();
        println!("  {} {:<12} {sw}  \x1b[2m{}\x1b[0m", if t.name == current { "▸" } else { " " }, t.name, t.blurb);
    }
    println!();
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut app::App, rx: &mpsc::Receiver<tab::Msg>, stop: &AtomicBool) -> std::io::Result<()> {
    let mut dirty = true;
    let mut pointer = "default";
    loop {
        // everything the terminals printed since the last frame
        while let Ok(msg) = rx.try_recv() {
            app.on_msg(msg);
            dirty = true;
        }
        if app.quit || stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let animating = app.animating();
        if dirty || animating {
            let mut shape = "default";
            terminal.draw(|f| shape = ui::draw(f, app))?;
            // pointer shape over buttons and dividers (OSC 22; ignored where unsupported)
            if shape != pointer {
                pointer = shape;
                let _ = write!(stdout(), "\x1b]22;{shape}\x07");
                let _ = stdout().flush();
            }
            dirty = false;
        }
        // ~60 fps while something moves, otherwise wake up rarely
        let wait = if animating { Duration::from_millis(16) } else { Duration::from_millis(40) };
        if event::poll(wait)? {
            loop {
                match event::read()? {
                    Event::Key(k) => app.on_key(k),
                    Event::Mouse(m) => app.on_mouse(m),
                    Event::Paste(text) => app.on_paste(&text),
                    // a resize redraws everything from scratch (no stale cells)
                    Event::Resize(..) => { let _ = terminal.clear(); }
                    _ => {}
                }
                dirty = true;
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }
}
