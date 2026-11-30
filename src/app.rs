//! App state and everything that changes it: commands, keys, mouse, drag & drop.

use crate::agents::{self, Agent};
use crate::cmd::{self, Quick};
use crate::config::{Config, CustomCli};
use crate::history;
use crate::layout::{self, Dir, Divider, Node, Side};
use crate::session::{self, Saved, SavedNode, SavedSpace, SavedTab};
use crate::tab::{encode_key, Msg, Status, Tab};
use crate::theme::{self, Theme};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use ratatui::style::Color;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A workspace: a named set of terminals with its own split layout.
pub struct Workspace {
    pub name: String,
    pub dir: PathBuf,
    pub tree: Option<Node>,
    pub focus: u64,
    pub zoom: bool,
    /// arranged by hand: stop tiling it automatically
    pub custom: bool,
}

pub struct Resume {
    pub all: Vec<history::Entry>,
    pub filter: String,
    pub sel: usize,
    pub wide: bool,
    pub loading: bool,
}

pub struct Picker {
    pub sel: usize,
    pub query: String,
}

pub struct AddCli {
    /// 0 name, 1 command
    pub field: usize,
    pub name: String,
    pub command: String,
}

pub enum Overlay {
    None,
    /// the command line, with the selected suggestion
    Bar(usize),
    Resume(Resume),
    /// pick a folder; `true` returns to the agent picker afterwards
    Folders(usize, bool),
    Picker(Picker),
    AddCli(AddCli),
    /// first-run setup: step and selected row
    Setup(usize, usize),
    /// the workspace list sliding over a small window
    Drawer,
    Help,
}

/// Something clickable on screen this frame.
#[derive(Clone, PartialEq)]
pub enum Hit {
    Session(usize),
    CloseSession(usize),
    NewSession,
    WsStep(isize),
    /// a pane's title bar: click focuses, drag moves the pane
    Pane(u64),
    Zoom(u64),
    Close(u64),
    Rotate(u64),
    NewTerminal,
    AddTerminal(usize),
    Resume,
    Help,
    Bar,
    Sidebar,
    Folders,
    /// run a line (start-screen chips)
    Run(String),
    ResumeRow(usize),
    FolderRow(usize),
    PickRow(usize),
    PickAdd,
    PickFolder,
    ToggleSkip,
    /// the permanent home workspace: the start screen with its input
    Home,
    BarRow(usize),
    SetupRow(usize),
    AddField(usize),
    AddSave,
    /// inside an open panel (swallows the click)
    Block,
    /// a full-screen backdrop that closes the open panel
    Dismiss,
}

impl Hit {
    /// Buttons light up under the pointer (titles and panels don't).
    pub fn hoverable(&self) -> bool {
        !matches!(self, Hit::Pane(_) | Hit::Block | Hit::Dismiss)
    }
}

pub enum Drag {
    Tab { id: u64, start: (u16, u16), at: (u16, u16), moved: bool },
    Divider { path: Vec<bool>, dir: Dir, parent: Rect },
}

/// A pane as drawn this frame.
pub struct PaneView {
    pub id: u64,
    pub rect: Rect,
    pub content: Rect,
}

/// One row of the command line's suggestion list.
pub struct Sugg {
    pub label: String,
    pub detail: String,
    pub icon: Option<(String, Color)>,
    pub hint: String,
    pub hits: Vec<usize>,
    pub action: Act,
    pub disabled: bool,
}

#[derive(Clone)]
pub enum Act {
    /// put this text in the input (a command that still needs its argument)
    Fill(String),
    /// run this line
    Run(String),
    Cd(PathBuf),
}

pub const INTRO_SECS: f32 = 1.5;

pub struct App {
    pub agents: Vec<Agent>,
    pub tabs: Vec<Tab>,
    pub spaces: Vec<Workspace>,
    pub active_ws: usize,
    pub cwd: PathBuf,
    pub cfg: Config,
    pub theme: Theme,
    /// a theme shown while choosing (command line or setup)
    pub preview: Option<Theme>,
    pub installed: HashSet<String>,
    pub detected: bool,
    pub input: String,
    pub cur: usize,
    hist: Option<usize>,
    pub overlay: Overlay,
    pub overlay_at: Instant,
    pub home: bool,
    pub toast: Option<(String, Instant, bool)>,
    pub start: Instant,
    pub intro: bool,
    pub quit: bool,
    quit_armed: Option<Instant>,
    tx: Sender<Msg>,
    cache: Arc<history::Cache>,
    next_id: u64,
    pub body: Rect,
    pub panes: Vec<PaneView>,
    pub dividers: Vec<Divider>,
    pub hits: Vec<(Rect, Hit)>,
    pub drag: Option<Drag>,
    pub mouse: Option<(u16, u16)>,
    pub opened_at: HashMap<u64, Instant>,
    /// when the shown workspace last changed (drives the ink wipe)
    pub switched_at: Instant,
    /// when keyboard focus last moved (drives the frame fade)
    pub focus_at: Instant,
    shown: (usize, Option<u64>),
    pub branch: String,
    branch_dir: PathBuf,
}

impl App {
    pub fn new(tx: Sender<Msg>, cwd: PathBuf, cfg: Config, intro: bool) -> App {
        let agents = agents::registry(&cfg.custom);
        let theme = theme::find(&cfg.theme);
        let mut app = App {
            agents, tabs: Vec::new(), spaces: Vec::new(), active_ws: 0, cwd, theme, preview: None, cfg,
            installed: HashSet::new(), detected: false,
            input: String::new(), cur: 0, hist: None,
            overlay: Overlay::None, overlay_at: Instant::now(), home: true, toast: None,
            start: Instant::now(), intro, quit: false, quit_armed: None,
            tx, cache: Arc::new(history::Cache::default()), next_id: 1,
            body: Rect::default(), panes: Vec::new(), dividers: Vec::new(),
            hits: Vec::new(), drag: None, mouse: None, opened_at: HashMap::new(),
            switched_at: Instant::now() - Duration::from_secs(5),
            focus_at: Instant::now() - Duration::from_secs(5),
            shown: (usize::MAX, None),
            branch: String::new(), branch_dir: PathBuf::new(),
        };
        app.detect();
        if !app.cfg.onboarded {
            let i = theme::all().iter().position(|t| t.name == app.cfg.theme).unwrap_or(0);
            app.overlay = Overlay::Setup(0, i);
        }
        app
    }

    fn detect(&mut self) {
        let (tx, list) = (self.tx.clone(), self.agents.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Detected(agents::detect(&list)));
        });
    }

    // ---------- queries ----------

    pub fn th(&self) -> &Theme {
        self.preview.as_ref().unwrap_or(&self.theme)
    }

    pub fn elapsed(&self) -> f32 {
        self.start.elapsed().as_secs_f32()
    }

    pub fn intro_running(&self) -> bool {
        self.intro && self.cfg.effects && self.cfg.onboarded && self.elapsed() < INTRO_SECS
    }

    pub fn tab(&self, id: u64) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn tab_mut(&mut self, id: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// The launcher shows when asked for, or when the current workspace has no terminals yet.
    pub fn showing_home(&self) -> bool {
        self.home || self.spaces.get(self.active_ws).is_none_or(|w| w.tree.is_none())
    }

    pub fn focused(&self) -> Option<u64> {
        if self.showing_home() { return None; }
        self.spaces.get(self.active_ws).map(|w| w.focus)
    }

    pub fn is_installed(&self, id: &str) -> bool {
        !self.detected || self.installed.contains(id)
    }

    /// Panes of the current workspace, in layout order.
    pub fn ordered(&self) -> Vec<u64> {
        self.spaces.get(self.active_ws).and_then(|w| w.tree.as_ref()).map(|t| t.leaves()).unwrap_or_default()
    }

    pub fn ws_of(&self, id: u64) -> Option<usize> {
        self.spaces.iter().position(|w| w.tree.as_ref().is_some_and(|t| t.contains(id)))
    }

    /// Agents waiting for an answer, everywhere: (workspace, pane id).
    pub fn waiting(&mut self) -> Vec<(usize, u64)> {
        let mut out = Vec::new();
        for wi in 0..self.spaces.len() {
            for id in self.spaces[wi].tree.as_ref().map(|t| t.leaves()).unwrap_or_default() {
                if self.tab_mut(id).is_some_and(|t| t.status() == Status::Waiting) {
                    out.push((wi, id));
                }
            }
        }
        out
    }

    /// Anything that needs frequent redraws (spinners, intro, ink drops, drags).
    pub fn animating(&mut self) -> bool {
        let fx = self.cfg.effects;
        if self.intro_running() || self.drag.is_some() || (fx && (self.showing_home()
            || self.overlay_at.elapsed() < Duration::from_millis(200)
            || self.switched_at.elapsed() < Duration::from_millis(300) || self.focus_at.elapsed() < Duration::from_millis(300)
            || self.opened_at.values().any(|t| t.elapsed() < Duration::from_millis(500)))) {
            return true;
        }
        self.tabs.iter_mut().any(|t| matches!(t.status(), Status::Working | Status::Waiting | Status::Starting))
    }

    pub fn say(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some((text.into(), Instant::now(), error));
    }

    /// Current git branch of the folder (read from .git/HEAD, cached per folder).
    fn refresh_branch(&mut self) {
        if self.branch_dir == self.cwd { return; }
        self.branch_dir = self.cwd.clone();
        self.branch.clear();
        let mut dir = Some(self.cwd.as_path());
        while let Some(d) = dir {
            if let Ok(head) = std::fs::read_to_string(d.join(".git").join("HEAD")) {
                let head = head.trim();
                self.branch = head.strip_prefix("ref: refs/heads/").map(str::to_string).unwrap_or_else(|| head.chars().take(7).collect());
                return;
            }
            dir = d.parent();
        }
    }

    // ---------- layout ----------

    /// Lay out the visible panes inside `body` and fit their terminals.
    pub fn fit(&mut self, body: Rect) {
        self.refresh_branch();
        let now_shown = (if self.showing_home() { usize::MAX - 1 } else { self.active_ws }, self.focused());
        if now_shown.0 != self.shown.0 && self.shown.0 != usize::MAX {
            self.switched_at = Instant::now();
        }
        if now_shown.1 != self.shown.1 {
            self.focus_at = Instant::now();
        }
        self.shown = now_shown;
        self.body = body;
        self.panes.clear();
        self.dividers.clear();
        if self.showing_home() {
            return;
        }
        let Some(ws) = self.spaces.get(self.active_ws) else { return };
        let Some(tree) = ws.tree.as_ref() else { return };
        let multi = !ws.zoom && tree.leaves().len() > 1;
        // every terminal sits in its own rounded frame; the title lives in the top border
        let inner = |r: Rect| Rect { x: r.x + 1, y: r.y + 1, width: r.width.saturating_sub(2), height: r.height.saturating_sub(2) };
        if multi {
            let (rects, dividers) = tree.layout(body);
            self.dividers = dividers;
            for (id, rect) in rects {
                self.panes.push(PaneView { id, rect, content: inner(rect) });
            }
        } else {
            self.panes.push(PaneView { id: ws.focus, rect: body, content: inner(body) });
        }
        let sizes: Vec<(u64, Rect)> = self.panes.iter().map(|p| (p.id, p.content)).collect();
        for (id, r) in sizes {
            if let Some(t) = self.tab_mut(id) {
                t.resize(r.height, r.width);
                t.unseen = false;
            }
        }
    }

    // ---------- workspaces ----------

    pub fn new_session(&mut self) {
        let dir = self.cwd.clone();
        self.spaces.push(Workspace { name: folder_name(&dir), dir, tree: None, focus: 0, zoom: false, custom: false });
        self.active_ws = self.spaces.len() - 1;
        self.home = false;
        self.overlay = Overlay::None;
    }

    /// The home workspace is always there: the start screen, its input, every agent.
    pub fn go_home(&mut self) {
        self.home = true;
        self.overlay = Overlay::None;
    }

    /// The ϟ switch: on, new agents start with their bypass/skip-permissions flag.
    pub fn toggle_skip(&mut self, to: Option<bool>) {
        self.cfg.skip = to.unwrap_or(!self.cfg.skip);
        self.say(if self.cfg.skip { "ϟ Auto mode on · new agents skip permission prompts" } else { "ϟ Auto mode off · new agents ask before acting" }, false);
    }

    pub fn switch_ws(&mut self, i: usize) {
        if i < self.spaces.len() {
            self.active_ws = i;
            self.home = false;
            self.cwd = self.spaces[i].dir.clone();
        }
    }

    /// The workspace new terminals go into (an empty one takes the folder's name).
    fn target_session(&mut self, dir: &Path) -> usize {
        if self.spaces.is_empty() {
            self.spaces.push(Workspace { name: folder_name(dir), dir: dir.to_path_buf(), tree: None, focus: 0, zoom: false, custom: false });
            self.active_ws = 0;
        }
        let w = &mut self.spaces[self.active_ws];
        if w.tree.is_none() {
            w.dir = dir.to_path_buf();
            w.name = folder_name(dir);
        }
        self.active_ws
    }

    pub fn close_session(&mut self, wi: usize) {
        if wi >= self.spaces.len() { return; }
        for id in self.spaces[wi].tree.as_ref().map(|t| t.leaves()).unwrap_or_default() {
            if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                let mut tab = self.tabs.remove(i);
                tab.kill();
            }
            self.opened_at.remove(&id);
        }
        self.spaces.remove(wi);
        if self.active_ws >= self.spaces.len() || self.active_ws > wi {
            self.active_ws = self.active_ws.saturating_sub(1);
        }
        self.home = false;
    }

    // ---------- terminals ----------

    /// Open an agent. `side` None = automatic (side by side, or next to the focused one).
    pub fn open(&mut self, agent: Agent, dir: PathBuf, line: String, side: Option<Side>) {
        if !agent.is_shell() && self.detected && !self.installed.contains(&agent.id) {
            self.say(format!("{} is not installed · `{}` is not on your PATH", agent.name, agent.cmd), true);
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let ws = self.target_session(&dir);
        let focus_rect = self.panes.iter().find(|p| p.id == self.spaces[ws].focus).map(|p| p.rect).unwrap_or(self.body);
        let place = side.unwrap_or_else(|| layout::natural_side(focus_rect));
        let (rows, cols) = match (self.spaces[ws].tree.is_some(), place) {
            (false, _) => (self.body.height.saturating_sub(2).max(10), self.body.width.saturating_sub(2).max(20)),
            (true, Side::Right | Side::Left) => (focus_rect.height.saturating_sub(2).max(10), (focus_rect.width / 2).max(20)),
            _ => ((focus_rect.height / 2).max(8), focus_rect.width.saturating_sub(2).max(20)),
        };
        match self.spawn_tab(id, agent, dir.clone(), line, rows, cols) {
            Ok(tab) => {
                self.tabs.push(tab);
                let body = self.body;
                let w = &mut self.spaces[ws];
                w.tree = Some(match w.tree.take() {
                    None => Node::Leaf(id),
                    Some(t) => t.insert(w.focus, id, place),
                });
                if side.is_some() {
                    w.custom = true;
                } else if !w.custom {
                    w.tree = layout::tiled(&w.tree.as_ref().map(|t| t.leaves()).unwrap_or_default(), body);
                }
                w.focus = id;
                w.zoom = false;
                self.active_ws = ws;
                self.home = false;
                self.overlay = Overlay::None;
                self.preview = None;
                self.opened_at.insert(id, Instant::now());
                let d = dir.to_string_lossy().to_string();
                self.cfg.remember_dir(&d);
                self.cfg.save();
                self.cwd = dir;
            }
            Err(e) => self.say(e, true),
        }
    }

    /// Start a terminal. A new Claude Code conversation gets its id up front, so kdr
    /// knows exactly which conversation to bring back next time.
    fn spawn_tab(&self, id: u64, agent: Agent, dir: PathBuf, mut line: String, rows: u16, cols: u16) -> Result<Tab, String> {
        if agent.id == "claude" && session::session_in(&line).is_none()
            && !line.split_whitespace().any(|w| matches!(w, "-c" | "--continue" | "-p" | "--print")) {
            line.push_str(&format!(" --session-id {}", session::new_uuid()));
        }
        let known = session::session_in(&line);
        let skip = agent.skip.as_ref().is_some_and(|f| line.split_whitespace().any(|w| w == f));
        let mut tab = Tab::spawn(id, agent, dir, line, rows, cols, self.tx.clone(), self.cfg.auto_trust)?;
        tab.session = known;
        tab.skip = skip;
        Ok(tab)
    }

    fn open_agent(&mut self, agent: Agent, side: Option<Side>) {
        let line = agent.command("", self.cfg.skip, None);
        let dir = self.cwd.clone();
        self.open(agent, dir, line, side);
    }

    pub fn close(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            let mut tab = self.tabs.remove(i);
            tab.kill();
        }
        self.detach(id);
        self.opened_at.remove(&id);
    }

    /// Take a pane out of whatever workspace holds it.
    fn detach(&mut self, id: u64) {
        let Some(wi) = self.ws_of(id) else { return };
        let body = self.body;
        let w = &mut self.spaces[wi];
        w.tree = w.tree.take().and_then(|t| t.remove(id));
        if !w.custom {
            w.tree = layout::tiled(&w.tree.as_ref().map(|t| t.leaves()).unwrap_or_default(), body);
        }
        match &w.tree {
            None => w.zoom = false,
            Some(t) => {
                if w.focus == id { w.focus = t.leaves()[0]; }
                if t.leaves().len() == 1 { w.zoom = false; }
            }
        }
    }

    pub fn focus(&mut self, id: u64) {
        if let Some(wi) = self.ws_of(id) {
            self.active_ws = wi;
            self.spaces[wi].focus = id;
            self.home = false;
            self.cwd = self.spaces[wi].dir.clone();
            if let Some(t) = self.tab_mut(id) { t.unseen = false; }
        }
    }

    fn cycle(&mut self, step: isize) {
        let order = self.ordered();
        if order.is_empty() { return; }
        let at = self.focused().and_then(|f| order.iter().position(|x| *x == f)).unwrap_or(0) as isize;
        let next = order[((at + step).rem_euclid(order.len() as isize)) as usize];
        self.focus(next);
    }

    fn nth(&self, arg: &str) -> Option<u64> {
        let n: usize = arg.trim().parse().ok()?;
        self.ordered().get(n.checked_sub(1)?).copied()
    }

    fn restart(&mut self, id: u64) {
        let Some(t) = self.tab(id) else { return };
        let (agent, dir, mut line) = (t.agent.clone(), t.cwd.clone(), t.line.clone());
        // the same conversation again when it was written, otherwise a fresh one
        if let Some(sid) = t.session.clone() {
            let on_disk = history::session_exists(&agent.id, &sid, &dir.to_string_lossy(), None) == Some(true);
            line = if on_disk { agent.command("", t.skip, Some(&sid)) } else { line.replace(&format!(" --session-id {sid}"), "") };
        }
        let (rows, cols) = t.size;
        let new_id = self.next_id;
        self.next_id += 1;
        match self.spawn_tab(new_id, agent, dir, line, rows, cols) {
            Ok(tab) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) { self.tabs[i] = tab; }
                if let Some(wi) = self.ws_of(id) {
                    let w = &mut self.spaces[wi];
                    w.tree = w.tree.take().map(|t| t.swap(id, new_id));
                    if w.focus == id { w.focus = new_id; }
                }
                self.opened_at.insert(new_id, Instant::now());
            }
            Err(e) => self.say(e, true),
        }
    }

    fn zoom_toggle(&mut self) {
        if let Some(w) = self.spaces.get_mut(self.active_ws) { w.zoom = !w.zoom; }
    }

    fn retile(&mut self) {
        let body = self.body;
        if let Some(w) = self.spaces.get_mut(self.active_ws) {
            w.custom = false;
            w.zoom = false;
            w.tree = layout::tiled(&w.tree.as_ref().map(|t| t.leaves()).unwrap_or_default(), body);
        }
    }

    fn rotate(&mut self, id: u64) {
        if let Some(w) = self.spaces.get_mut(self.active_ws) {
            if let Some(t) = w.tree.as_mut() {
                if t.rotate(id) { w.custom = true; }
            }
        }
    }

    fn swap_with(&mut self, other: u64) {
        let Some(me) = self.focused() else { return };
        if me == other { return; }
        if let Some(w) = self.spaces.get_mut(self.active_ws) {
            w.tree = w.tree.take().map(|t| t.swap(me, other));
            w.custom = true;
        }
    }

    // ---------- saving and restoring ----------

    /// Everything open right now, with each agent's conversation, for the next start.
    pub fn snapshot(&self) -> Saved {
        // which conversation each agent terminal holds, read from the agents' own history
        let mut groups: HashMap<(String, PathBuf), Vec<(u64, u64, Option<String>)>> = HashMap::new();
        for t in &self.tabs {
            if t.exited || t.agent.is_shell() || t.at_shell() || agents::resume_command(&t.agent.id, "x").is_none() { continue; }
            groups.entry((t.agent.id.clone(), t.cwd.clone())).or_default().push((t.id, t.started, t.session.clone()));
        }
        let mut found_in: HashMap<PathBuf, Vec<history::Entry>> = HashMap::new();
        let mut sessions: HashMap<u64, String> = HashMap::new();
        for ((cli, dir), tabs) in groups {
            let list = found_in.entry(dir.clone()).or_insert_with(|| history::history_list(&self.cache, &dir.to_string_lossy(), None, None));
            let found: Vec<(String, u64, u64)> = list.iter().filter(|e| e.cli == cli)
                .map(|e| (e.id.clone(), if e.created == 0 { e.updated } else { e.created }, e.updated)).collect();
            sessions.extend(session::assign(&tabs, &found));
        }
        let saved_tab = |t: &Tab| -> SavedTab {
            if t.agent.is_shell() || t.at_shell() {
                // a shell (or an agent that already quit back to its shell): the folder it is in now
                let cwd = t.live_cwd().unwrap_or_else(|| t.cwd.clone());
                return SavedTab { agent: "shell".into(), cwd: cwd.to_string_lossy().into(), session: None, skip: false };
            }
            SavedTab { agent: t.agent.id.clone(), cwd: t.cwd.to_string_lossy().into(), session: sessions.get(&t.id).cloned(), skip: t.skip }
        };
        fn conv(n: &Node, tab: &dyn Fn(u64) -> Option<SavedTab>) -> Option<SavedNode> {
            match n {
                Node::Leaf(id) => tab(*id).map(|tab| SavedNode::Leaf { tab }),
                Node::Split { dir, ratio, a, b } => match (conv(a, tab), conv(b, tab)) {
                    (Some(a), Some(b)) => Some(SavedNode::Split { row: *dir == Dir::Row, ratio: *ratio, a: Box::new(a), b: Box::new(b) }),
                    (Some(n), None) | (None, Some(n)) => Some(n),
                    (None, None) => None,
                },
            }
        }
        let lookup = |id: u64| self.tab(id).filter(|t| !t.exited).map(saved_tab);
        let spaces = self.spaces.iter().map(|w| {
            let leaves = w.tree.as_ref().map(|t| t.leaves()).unwrap_or_default();
            let live: Vec<u64> = leaves.iter().copied().filter(|id| lookup(*id).is_some()).collect();
            SavedSpace {
                name: w.name.clone(), dir: w.dir.to_string_lossy().into(),
                tree: w.tree.as_ref().and_then(|t| conv(t, &lookup)),
                focus: live.iter().position(|id| *id == w.focus).unwrap_or(0),
                zoom: w.zoom, custom: w.custom,
            }
        }).collect();
        Saved { version: 1, cwd: self.cwd.to_string_lossy().into(), home: self.home, active: self.active_ws, spaces }
    }

    /// Bring back what was open last time. Returns how many terminals came back.
    pub fn restore(&mut self, saved: Saved) -> usize {
        let (rows, cols) = (self.body.height.saturating_sub(2).max(10), self.body.width.saturating_sub(2).max(20));
        let mut started = 0;
        for sp in saved.spaces {
            let mut ids = Vec::new();
            let tree = sp.tree.and_then(|n| self.restore_node(n, rows, cols, &mut ids));
            started += ids.len();
            let dir = PathBuf::from(&sp.dir);
            if tree.is_none() && !dir.is_dir() { continue; }
            let focus = ids.get(sp.focus).or(ids.first()).copied().unwrap_or(0);
            self.spaces.push(Workspace { name: sp.name, dir, tree, focus, zoom: sp.zoom && ids.len() > 1, custom: sp.custom });
        }
        // empty leftovers are not worth a tab of their own
        self.spaces.retain(|w| w.tree.is_some());
        self.active_ws = saved.active.min(self.spaces.len().saturating_sub(1));
        self.home = saved.home || self.spaces.is_empty();
        let cwd = PathBuf::from(&saved.cwd);
        if cwd.is_dir() { self.cwd = cwd; }
        started
    }

    fn restore_node(&mut self, n: SavedNode, rows: u16, cols: u16, ids: &mut Vec<u64>) -> Option<Node> {
        match n {
            SavedNode::Leaf { tab } => {
                let agent = agents::by_id(&self.agents, &tab.agent).cloned()?;
                if !agent.is_shell() && self.detected && !self.installed.contains(&agent.id) { return None; }
                let dir = Some(PathBuf::from(&tab.cwd)).filter(|d| d.is_dir()).unwrap_or_else(|| self.cwd.clone());
                let on_disk = |sid: &str| history::session_exists(&agent.id, sid, &dir.to_string_lossy(), None) != Some(false);
                let resume = tab.session.as_deref().filter(|sid| on_disk(sid));
                let line = agent.command("", tab.skip, resume);
                let id = self.next_id;
                self.next_id += 1;
                match self.spawn_tab(id, agent, dir, line, rows, cols) {
                    Ok(t) => {
                        self.tabs.push(t);
                        self.opened_at.insert(id, Instant::now());
                        ids.push(id);
                        Some(Node::Leaf(id))
                    }
                    Err(_) => None,
                }
            }
            SavedNode::Split { row, ratio, a, b } => {
                let a = self.restore_node(*a, rows, cols, ids);
                let b = self.restore_node(*b, rows, cols, ids);
                match (a, b) {
                    (Some(a), Some(b)) => Some(Node::Split { dir: if row { Dir::Row } else { Dir::Col }, ratio: ratio.clamp(0.12, 0.88), a: Box::new(a), b: Box::new(b) }),
                    (Some(n), None) | (None, Some(n)) => Some(n),
                    (None, None) => None,
                }
            }
        }
    }

    // ---------- background messages ----------

    pub fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::Output(id, bytes) => {
                let visible = self.panes.iter().any(|p| p.id == id);
                if let Some(t) = self.tab_mut(id) {
                    t.feed(&bytes);
                    if !visible { t.unseen = true; }
                }
            }
            Msg::Exit(id) => if let Some(t) = self.tab_mut(id) { t.exited = true; },
            Msg::Sessions(list, wide) => {
                if let Overlay::Resume(r) = &mut self.overlay {
                    if r.wide == wide {
                        r.all = list;
                        r.loading = false;
                        r.sel = 0;
                    }
                }
            }
            Msg::Detected(found) => {
                self.installed = found;
                self.detected = true;
            }
        }
    }

    // ---------- the command line ----------

    /// Suggestions for what is typed, ade/opencode style: commands, then their arguments.
    pub fn suggestions(&self) -> (String, Vec<Sugg>) {
        let input = self.input.trim_start().trim_start_matches('/');
        if let Some((word, rest)) = input.split_once(' ') {
            if let Some(c) = cmd::find_command(word) {
                if let Some(arg) = c.arg {
                    let q = rest.trim();
                    let mut out = self.arg_options(c.name, arg, q);
                    if !q.is_empty() {
                        out.sort_by_key(|s| std::cmp::Reverse(cmd::fuzzy(q, &s.label).map(|m| m.0).unwrap_or(-999)));
                    }
                    let what = arg.trim_matches(|ch| ch == '<' || ch == '>');
                    return (if what == c.name { format!("choose a {what}") } else { format!("{} › {what}", c.name) }, out);
                }
            }
            return ("run".into(), Vec::new());
        }
        let q = input.to_lowercase();
        let mut scored: Vec<(i32, Sugg)> = Vec::new();
        for c in cmd::COMMANDS {
            let alias = c.aliases.contains(&q.as_str());
            let m = cmd::fuzzy(&q, c.name);
            if m.is_none() && !alias { continue; }
            let (score, hits) = m.unwrap_or((0, Vec::new()));
            let action = if c.arg.is_some() && !c.optional { Act::Fill(format!("{} ", c.name)) } else { Act::Run(c.name.to_string()) };
            scored.push((if alias { 1000 } else { score }, Sugg {
                label: c.name.into(), detail: c.desc.into(), icon: None,
                hint: c.arg.map(str::to_string).unwrap_or_default(), hits, action, disabled: false,
            }));
        }
        if !q.is_empty() {
            for a in &self.agents {
                let alias = a.aliases.iter().find(|al| al.starts_with(&q));
                let m = alias.map(|al| (900 - al.len() as i32, (0..q.len()).collect())).or_else(|| cmd::fuzzy(&q, &a.name).map(|(s, _)| (s, Vec::new())));
                let Some((score, hits)) = m else { continue };
                let ok = self.is_installed(&a.id);
                scored.push((score, Sugg {
                    label: alias.cloned().unwrap_or_else(|| a.short().to_string()), detail: format!("open {}", a.name),
                    icon: Some((a.glyph.clone(), a.color)), hint: if ok { String::new() } else { "not installed".into() },
                    hits, action: Act::Run(a.short().to_string()), disabled: !ok,
                }));
            }
            scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
        }
        ("commands".into(), scored.into_iter().map(|(_, s)| s).collect())
    }

    fn arg_options(&self, name: &str, arg: &str, q: &str) -> Vec<Sugg> {
        let keep = |label: &str| q.is_empty() || cmd::fuzzy(q, label).is_some();
        let hits = |label: &str| cmd::fuzzy(q, label).map(|m| m.1).unwrap_or_default();
        match arg {
            "<agent>" => self.agents.iter().filter(|a| keep(&a.name) || a.aliases.iter().any(|al| al.starts_with(q))).map(|a| {
                let ok = self.is_installed(&a.id);
                Sugg {
                    label: a.name.clone(), detail: a.vendor.clone(), icon: Some((a.glyph.clone(), a.color)),
                    hint: if ok { a.short().to_string() } else { "not installed".into() }, hits: hits(&a.name),
                    action: Act::Run(format!("{name} {}", a.short())), disabled: !ok,
                }
            }).collect(),
            "<terminal>" => self.ordered().iter().enumerate().filter_map(|(i, id)| {
                let t = self.tab(*id)?;
                let label = format!("{} {}", i + 1, t.agent.name);
                keep(&label).then(|| Sugg {
                    hits: hits(&label), label, detail: t.title(), icon: Some((t.agent.glyph.clone(), t.agent.color)),
                    hint: String::new(), action: Act::Run(format!("{name} {}", i + 1)), disabled: false,
                })
            }).collect(),
            "<theme>" => theme::all().into_iter().filter(|t| keep(t.label) || keep(t.name)).map(|t| Sugg {
                hits: hits(t.label), label: t.label.into(), detail: t.blurb.into(),
                icon: Some(("●".into(), t.accent)), hint: if t.name == self.theme.name { "current".into() } else { String::new() },
                action: Act::Run(format!("theme {}", t.name)), disabled: false,
            }).collect(),
            "<folder>" => {
                let mut dirs: Vec<PathBuf> = Vec::new();
                if let Ok(entries) = std::fs::read_dir(&self.cwd) {
                    let mut sub: Vec<PathBuf> = entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                        .filter(|e| !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
                    sub.sort();
                    dirs.extend(sub);
                }
                if let Some(parent) = self.cwd.parent() { dirs.insert(0, parent.to_path_buf()); }
                for r in &self.cfg.recent { let p = PathBuf::from(r); if !dirs.contains(&p) && p.is_dir() { dirs.push(p); } }
                dirs.into_iter().filter(|d| keep(&pretty(d))).take(40).map(|d| Sugg {
                    hits: hits(&pretty(&d)), label: pretty(&d), detail: String::new(), icon: Some(("⌂".into(), self.th().muted)),
                    hint: String::new(), action: Act::Cd(d), disabled: false,
                }).collect()
            }
            "<cli>" => self.agents.iter().filter(|a| a.custom && keep(&a.name)).map(|a| Sugg {
                label: a.name.clone(), detail: format!("{} {}", a.cmd, a.args), icon: Some((a.glyph.clone(), a.color)),
                hint: a.id.clone(), hits: hits(&a.name), action: Act::Run(format!("{name} {}", a.id)), disabled: false,
            }).collect(),
            _ => Vec::new(),
        }
    }

    /// Run a line from the command line: a named command, or quick words.
    pub fn exec(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() { return; }
        self.cfg.remember_line(line);
        self.hist = None;
        let bare = line.trim_start_matches('/');
        let (word, arg) = bare.split_once(' ').map(|(w, a)| (w, a.trim())).unwrap_or((bare, ""));
        if let Some(c) = cmd::find_command(word) {
            if c.name != "cd" {
                self.command(c.name, arg);
                self.cfg.save();
                return;
            }
        }
        match cmd::parse(bare, &self.cwd, &self.cfg.recent, &self.agents) {
            Quick::Nothing => {}
            Quick::Open { agent, dir, args } => {
                let dir = dir.unwrap_or_else(|| self.cwd.clone());
                let line = agent.command(&args, self.cfg.skip, None);
                self.open(agent, dir, line, None);
            }
            Quick::Cd(dir) => self.change_dir(dir),
            Quick::Run { dir, line } => {
                let dir = dir.unwrap_or_else(|| self.cwd.clone());
                let shell = agents::shell(&self.agents);
                self.open(shell, dir, line, None);
            }
            Quick::Error(e) => self.say(e, true),
        }
        self.cfg.save();
    }

    fn command(&mut self, name: &str, arg: &str) {
        let side = match name { "right" => Some(Side::Right), "down" => Some(Side::Bottom), _ => None };
        match name {
            "new" | "right" | "down" => {
                if arg.is_empty() { return self.open_picker(); }
                match agents::find(&self.agents, arg).or_else(|| self.agents.iter().find(|a| a.name.eq_ignore_ascii_case(arg))) {
                    Some(a) => { let a = a.clone(); self.open_agent(a, side) }
                    None => self.say(format!("No agent called {arg}"), true),
                }
            }
            "close" => if let Some(id) = self.focused() { self.close(id) },
            "zoom" => self.zoom_toggle(),
            "focus" => if let Some(id) = self.nth(arg) { self.focus(id) },
            "swap" => if let Some(id) = self.nth(arg) { self.swap_with(id) },
            "rotate" => if let Some(id) = self.focused() { self.rotate(id) },
            "tile" => self.retile(),
            "restart" => if let Some(id) = self.focused() { self.restart(id) },
            "resume" => self.open_resume(arg.to_string(), false),
            "workspace" => { self.new_session(); self.open_picker(); }
            "rename" => if let Some(w) = self.spaces.get_mut(self.active_ws) { if !arg.is_empty() { w.name = arg.to_string(); } },
            "theme" => {
                if arg.is_empty() { return self.open_bar("theme "); }
                let t = theme::find(arg);
                self.cfg.theme = t.name.to_string();
                self.say(format!("Theme: {}", t.label), false);
                self.theme = t;
                self.preview = None;
            }
            "effects" => { self.cfg.effects = !self.cfg.effects; self.say(if self.cfg.effects { "Effects on" } else { "Effects off · calm mode" }, false); }
            "fade" => { self.cfg.fade = !self.cfg.fade; self.say(if self.cfg.fade { "Inactive terminals dimmed" } else { "No dimming" }, false); }
            "skip" => self.toggle_skip(match arg { "on" => Some(true), "off" => Some(false), _ => None }),
            "home" => self.go_home(),
            "trust" => {
                self.cfg.auto_trust = !self.cfg.auto_trust;
                self.say(if self.cfg.auto_trust { "'Trust this folder?' is answered for you" } else { "You answer 'trust this folder?' yourself" }, false);
            }
            "add" => {
                let mut words = arg.split_whitespace();
                match (words.next(), words.collect::<Vec<_>>().join(" ")) {
                    (Some(n), c) if !c.is_empty() => self.add_cli(n, &c),
                    (Some(n), _) => self.set_overlay(Overlay::AddCli(AddCli { field: 1, name: n.to_string(), command: n.to_lowercase() })),
                    _ => self.open_add(),
                }
            }
            "remove" => {
                let before = self.cfg.custom.len();
                let key = agents::slug(arg);
                self.cfg.custom.retain(|c| agents::slug(if c.id.is_empty() { &c.name } else { &c.id }) != key);
                if self.cfg.custom.len() < before {
                    self.agents = agents::registry(&self.cfg.custom);
                    self.say(format!("Removed {arg}"), false);
                } else {
                    self.say(format!("No CLI of yours called {arg}"), true);
                }
            }
            "sidebar" => self.cfg.sidebar = !self.cfg.sidebar,
            "setup" => {
                let i = theme::all().iter().position(|t| t.name == self.theme.name).unwrap_or(0);
                self.set_overlay(Overlay::Setup(0, i));
            }
            "help" => self.set_overlay(Overlay::Help),
            "quit" => self.request_quit(),
            _ => {}
        }
    }

    fn open_add(&mut self) {
        self.set_overlay(Overlay::AddCli(AddCli { field: 0, name: String::new(), command: String::new() }));
    }

    pub fn add_cli(&mut self, name: &str, command: &str) {
        let program = command.split_whitespace().next().unwrap_or("").to_string();
        let cli = CustomCli { name: name.to_string(), command: command.trim().to_string(), ..Default::default() };
        let id = agents::slug(name);
        self.cfg.custom.retain(|c| agents::slug(if c.id.is_empty() { &c.name } else { &c.id }) != id);
        self.cfg.custom.push(cli);
        self.cfg.save();
        self.agents = agents::registry(&self.cfg.custom);
        if crate::os::which(&program).is_some() { self.installed.insert(id.clone()); }
        self.detect();
        let found = crate::os::which(&program).is_some();
        self.overlay = Overlay::None;
        self.say(if found { format!("Added {name} · open it with `{id}` or from + terminal") } else { format!("Added {name} · `{program}` is not on your PATH yet") }, !found);
    }

    pub fn open_bar(&mut self, text: &str) {
        self.input = text.to_string();
        self.cur = self.input.chars().count();
        self.set_overlay(Overlay::Bar(0));
        self.update_preview();
    }

    /// Live theme preview while a theme is highlighted in the command line.
    fn update_preview(&mut self) {
        self.preview = None;
        if let Overlay::Bar(sel) = self.overlay {
            let (_, list) = self.suggestions();
            if let Some(Sugg { action: Act::Run(line), .. }) = list.get(sel) {
                if let Some(name) = line.strip_prefix("theme ") {
                    self.preview = Some(theme::find(name));
                }
            }
        }
    }

    /// Work in another folder: new terminals open there.
    pub fn change_dir(&mut self, dir: PathBuf) {
        let shown = pretty(&dir);
        self.cfg.remember_dir(&dir.to_string_lossy());
        self.cwd = dir.clone();
        self.overlay = Overlay::None;
        if let Some(w) = self.spaces.get_mut(self.active_ws) {
            if w.tree.is_none() {
                w.name = folder_name(&dir);
                w.dir = dir;
            }
        }
        self.say(format!("→ {shown} · new terminals open here"), false);
    }

    fn set_overlay(&mut self, o: Overlay) {
        self.overlay = o;
        self.overlay_at = Instant::now();
    }

    pub fn open_picker(&mut self) {
        self.set_overlay(Overlay::Picker(Picker { sel: 0, query: String::new() }));
    }

    pub fn open_resume(&mut self, filter: String, wide: bool) {
        self.set_overlay(Overlay::Resume(Resume { all: Vec::new(), filter, sel: 0, wide, loading: true }));
        let mut folders = vec![self.cwd.to_string_lossy().to_string()];
        if wide {
            for r in &self.cfg.recent {
                if !folders.contains(r) { folders.push(r.clone()); }
            }
        }
        let (tx, cache) = (self.tx.clone(), self.cache.clone());
        std::thread::spawn(move || {
            let mut all = Vec::new();
            for f in folders {
                all.extend(history::history_list(&cache, &f, None, None));
            }
            all.sort_by(|a, b| b.updated.cmp(&a.updated));
            let mut seen = HashSet::new();
            all.retain(|e| seen.insert((e.cli.clone(), e.id.clone())));
            let _ = tx.send(Msg::Sessions(all, wide));
        });
    }

    pub fn resume_matches(&self) -> Vec<&history::Entry> {
        let Overlay::Resume(r) = &self.overlay else { return Vec::new() };
        let words: Vec<String> = r.filter.to_lowercase().split_whitespace().map(str::to_string).collect();
        r.all.iter().filter(|e| {
            let hay = format!("{} {} {}", e.title, e.cli, e.cwd).to_lowercase();
            let alias = agents::by_id(&self.agents, &e.cli).map(|a| a.aliases.join(" ")).unwrap_or_default();
            words.iter().all(|w| hay.contains(w) || alias.contains(w.as_str()))
        }).collect()
    }

    /// Agents for the picker: installed ones first, then a shell, then the missing ones.
    pub fn picker_items(&self) -> Vec<(Agent, bool)> {
        let q = match &self.overlay { Overlay::Picker(p) => p.query.to_lowercase(), _ => String::new() };
        let fits = |a: &Agent| q.is_empty() || cmd::fuzzy(&q, &a.name).is_some() || a.aliases.iter().any(|al| al.starts_with(&q));
        let mut v: Vec<(Agent, bool)> = self.agents.iter().filter(|a| !a.is_shell() && self.is_installed(&a.id) && fits(a)).map(|a| (a.clone(), true)).collect();
        let shell = agents::shell(&self.agents);
        if fits(&shell) { v.push((shell, true)); }
        v.extend(self.agents.iter().filter(|a| !a.is_shell() && !self.is_installed(&a.id) && fits(a)).map(|a| (a.clone(), false)));
        v
    }

    fn pick(&mut self, i: usize) {
        let items = self.picker_items();
        let Some((agent, ok)) = items.get(i).cloned() else { return };
        if !ok {
            self.say(format!("{} is not installed · `{}` is not on your PATH", agent.name, agent.cmd), true);
            return;
        }
        self.overlay = Overlay::None;
        self.open_agent(agent, None);
    }

    pub fn folder_items(&self) -> Vec<String> {
        let mut v = vec![self.cwd.to_string_lossy().to_string()];
        for w in &self.spaces {
            let d = w.dir.to_string_lossy().to_string();
            if !v.contains(&d) { v.push(d); }
        }
        for r in &self.cfg.recent {
            if !v.contains(r) && Path::new(r).is_dir() { v.push(r.clone()); }
        }
        v.truncate(12);
        v
    }

    /// Leave kdr. Plain shells close without asking; running agents need a second press.
    pub fn request_quit(&mut self) {
        let running = self.tabs.iter().filter(|t| !t.at_shell()).count();
        if running == 0 || self.quit_armed.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
            self.quit = true;
        } else {
            self.quit_armed = Some(Instant::now());
            self.say(format!("{running} agent{} still running · press again to quit", if running == 1 { "" } else { "s" }), true);
        }
    }

    // ---------- first-run setup ----------

    pub const SETUP_EFFECTS: [(&'static str, &'static str); 2] = [
        ("Animated", "drop intro, soft wipes, pulses and live spinners"),
        ("Calm", "no animation — just status colours"),
    ];

    pub fn setup_options(&self) -> Vec<(String, bool)> {
        vec![
            ("Dim the terminals I'm not typing in".into(), self.cfg.fade),
            ("Answer agents' 'trust this folder?' for me".into(), self.cfg.auto_trust),
            ("Start agents with skip-permissions".into(), self.cfg.skip),
            ("Start kdr  →".into(), false),
        ]
    }

    fn setup_key(&mut self, code: KeyCode) {
        let Overlay::Setup(step, sel) = self.overlay else { return };
        let themes = theme::all();
        let count = match step { 0 => themes.len(), 1 => 2, _ => 4 };
        match code {
            KeyCode::Up | KeyCode::Char('k') => self.setup_select(step, sel.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => self.setup_select(step, (sel + 1).min(count - 1)),
            KeyCode::Enter | KeyCode::Char(' ') => self.setup_choose(step, sel),
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Left if step > 0 => {
                let back = if step == 1 { themes.iter().position(|t| t.name == self.cfg.theme).unwrap_or(0) } else { usize::from(!self.cfg.effects) };
                self.setup_select(step - 1, back);
                self.overlay_at = Instant::now();
            }
            KeyCode::Esc => self.finish_setup(),
            _ => {}
        }
    }

    pub fn setup_select(&mut self, step: usize, sel: usize) {
        self.overlay = Overlay::Setup(step, sel);
        if step == 0 {
            self.preview = theme::all().get(sel).cloned();
        }
    }

    pub fn setup_choose(&mut self, step: usize, sel: usize) {
        match step {
            0 => {
                let t = theme::all().get(sel).cloned().unwrap_or_else(|| theme::find("kdr"));
                self.cfg.theme = t.name.to_string();
                self.theme = t;
                self.preview = None;
                self.set_overlay(Overlay::Setup(1, usize::from(!self.cfg.effects)));
            }
            1 => {
                self.cfg.effects = sel == 0;
                self.set_overlay(Overlay::Setup(2, 3));
            }
            _ => match sel {
                0 => self.cfg.fade = !self.cfg.fade,
                1 => self.cfg.auto_trust = !self.cfg.auto_trust,
                2 => self.cfg.skip = !self.cfg.skip,
                _ => self.finish_setup(),
            },
        }
    }

    fn finish_setup(&mut self) {
        self.cfg.onboarded = true;
        self.cfg.save();
        self.preview = None;
        self.overlay = Overlay::None;
        // the ink intro plays right after choosing (with effects on)
        self.start = Instant::now();
        self.intro = self.cfg.effects;
    }

    // ---------- keyboard ----------

    pub fn on_key(&mut self, k: KeyEvent) {
        if k.kind == KeyEventKind::Release {
            return;
        }
        let alt = k.modifiers.contains(KeyModifiers::ALT) && !k.modifiers.contains(KeyModifiers::CONTROL);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL) && !k.modifiers.contains(KeyModifiers::ALT);
        // Ctrl+Q opens the command line (ade's prefix); on an empty command line it quits
        if ctrl && k.code == KeyCode::Char('q') {
            if matches!(self.overlay, Overlay::Bar(_)) && self.input.is_empty() {
                self.overlay = Overlay::None;
                self.request_quit();
            } else if !matches!(self.overlay, Overlay::Setup(..)) {
                self.open_bar("");
            }
            return;
        }
        if alt && !matches!(self.overlay, Overlay::Setup(..)) && self.global(k.code) {
            return;
        }
        match &self.overlay {
            Overlay::Help => { self.overlay = Overlay::None; return; }
            Overlay::Drawer => {
                if matches!(k.code, KeyCode::Esc) || (ctrl && k.code == KeyCode::Char('c')) { self.overlay = Overlay::None; }
                return;
            }
            Overlay::Setup(..) => { self.setup_key(k.code); return; }
            Overlay::Resume(_) => { self.resume_key(k); return; }
            Overlay::Folders(..) => { self.folders_key(k); return; }
            Overlay::Picker(_) => { self.picker_key(k); return; }
            Overlay::AddCli(_) => { self.addcli_key(k); return; }
            Overlay::Bar(_) => { self.bar_key(k); return; }
            Overlay::None => {}
        }
        if self.showing_home() {
            self.home_key(k);
            return;
        }
        let Some(id) = self.focused() else { return };
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        match k.code {
            KeyCode::PageUp if shift => { if let Some(t) = self.tab_mut(id) { let n = t.size.0 as isize / 2; t.scroll(n); } return; }
            KeyCode::PageDown if shift => { if let Some(t) = self.tab_mut(id) { let n = t.size.0 as isize / 2; t.scroll(-n); } return; }
            _ => {}
        }
        if self.tab(id).is_some_and(|t| t.exited) {
            if k.code == KeyCode::Enter { self.restart(id); }
            return;
        }
        // Ctrl+C step by step: the agent gets it; at an empty shell prompt it closes the terminal
        if k.code == KeyCode::Char('c') && k.modifiers == KeyModifiers::CONTROL && self.tab(id).is_some_and(|t| t.at_shell()) {
            self.close(id);
            if self.showing_home() {
                self.say("terminal closed · ctrl+c again leaves kdr", false);
            }
            return;
        }
        if let Some(t) = self.tab_mut(id) {
            let bytes = encode_key(&k, t.parser.screen().application_cursor());
            if !bytes.is_empty() { t.write(&bytes); }
        }
    }

    /// Alt shortcuts that work everywhere. Returns false to let the key through.
    fn global(&mut self, code: KeyCode) -> bool {
        let has_tabs = !self.spaces.is_empty();
        match code {
            KeyCode::Char('i') | KeyCode::Char('k') => self.open_bar(""),
            KeyCode::Char('n') => self.open_picker(),
            KeyCode::Char('t') => { self.new_session(); self.open_picker(); }
            KeyCode::Char('h') => if has_tabs && self.home { self.home = false; } else { self.go_home(); },
            KeyCode::Char('r') => self.open_resume(String::new(), false),
            KeyCode::Char('/') | KeyCode::Char('?') => self.set_overlay(Overlay::Help),
            KeyCode::Char('b') => self.cfg.sidebar = !self.cfg.sidebar,
            KeyCode::Char('z') => self.zoom_toggle(),
            KeyCode::Char('o') => if let Some(id) = self.focused() { self.rotate(id) },
            KeyCode::Char('w') => if let Some(id) = self.focused() { self.close(id) },
            KeyCode::Char('q') => self.request_quit(),
            KeyCode::Char('a') => {
                // jump to the next agent that needs an answer
                let w = self.waiting();
                if let Some((_, id)) = w.iter().find(|(_, id)| Some(*id) != self.focused()).or(w.first()) { self.focus(*id); }
            }
            KeyCode::Char(c @ '1'..='9') => self.switch_ws(c as usize - '1' as usize),
            KeyCode::Char('[') => self.cycle(-1),
            KeyCode::Char(']') => self.cycle(1),
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down if has_tabs && !self.showing_home() => {
                let (dx, dy) = match code { KeyCode::Left => (-1, 0), KeyCode::Right => (1, 0), KeyCode::Up => (0, -1), _ => (0, 1) };
                let rects: Vec<(u64, Rect)> = self.panes.iter().map(|p| (p.id, p.rect)).collect();
                match self.focused().and_then(|f| layout::neighbor(&rects, f, dx, dy)) {
                    Some(n) => self.focus(n),
                    None if dy == 0 => self.cycle(dx as isize),
                    None => {}
                }
            }
            _ => return false,
        }
        true
    }

    /// Typing into `self.input` (start screen and command line share this).
    fn edit_input(&mut self, k: &KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let chars: Vec<char> = self.input.chars().collect();
        match k.code {
            KeyCode::Char('u') if ctrl => { self.input = chars[self.cur..].iter().collect(); self.cur = 0; }
            KeyCode::Char('a') if ctrl => self.cur = 0,
            KeyCode::Char('e') if ctrl => self.cur = chars.len(),
            KeyCode::Char('w') if ctrl => {
                let mut i = self.cur;
                while i > 0 && chars[i - 1] == ' ' { i -= 1; }
                while i > 0 && chars[i - 1] != ' ' { i -= 1; }
                self.input = chars[..i].iter().chain(chars[self.cur..].iter()).collect();
                self.cur = i;
            }
            KeyCode::Char(c) if !ctrl => {
                let mut v = chars;
                v.insert(self.cur, c);
                self.input = v.into_iter().collect();
                self.cur += 1;
            }
            KeyCode::Backspace if self.cur > 0 => {
                let mut v = chars;
                v.remove(self.cur - 1);
                self.input = v.into_iter().collect();
                self.cur -= 1;
            }
            KeyCode::Delete if self.cur < chars.len() => {
                let mut v = chars;
                v.remove(self.cur);
                self.input = v.into_iter().collect();
            }
            KeyCode::Left => self.cur = self.cur.saturating_sub(1),
            KeyCode::Right => self.cur = (self.cur + 1).min(chars.len()),
            KeyCode::Home => self.cur = 0,
            KeyCode::End => self.cur = chars.len(),
            _ => return false,
        }
        true
    }

    fn home_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Char('c') if ctrl => {
                if !self.input.is_empty() { self.input.clear(); self.cur = 0; } else { self.request_quit(); }
            }
            KeyCode::Char('d') if ctrl && self.input.is_empty() => self.request_quit(),
            KeyCode::Enter if self.input.trim().is_empty() => self.open_picker(),
            KeyCode::Enter => {
                let line = std::mem::take(&mut self.input);
                self.cur = 0;
                self.exec(&line);
            }
            KeyCode::Up | KeyCode::Down => self.history_step(k.code == KeyCode::Up),
            KeyCode::Tab => {
                let (_, list) = self.suggestions();
                if let Some(s) = list.first() { let a = s.action.clone(); self.apply_fill(&a); }
            }
            KeyCode::Esc => {
                if !self.spaces.is_empty() && self.home { self.home = false; } else { self.input.clear(); self.cur = 0; }
            }
            _ => { self.edit_input(&k); }
        }
    }

    fn history_step(&mut self, up: bool) {
        let h = &self.cfg.history;
        if h.is_empty() { return; }
        let pos = match (self.hist, up) {
            (None, true) => Some(h.len() - 1),
            (Some(p), true) => Some(p.saturating_sub(1)),
            (Some(p), false) if p + 1 < h.len() => Some(p + 1),
            _ => None,
        };
        self.hist = pos;
        self.input = pos.map(|p| h[p].clone()).unwrap_or_default();
        self.cur = self.input.chars().count();
    }

    fn apply_fill(&mut self, act: &Act) {
        match act {
            Act::Fill(t) => self.input = t.clone(),
            Act::Run(t) => self.input = format!("{t} "),
            Act::Cd(d) => self.input = format!("cd {}", d.display()),
        }
        self.cur = self.input.chars().count();
    }

    fn run_act(&mut self, act: Act) {
        self.input.clear();
        self.cur = 0;
        self.overlay = Overlay::None;
        self.preview = None;
        match act {
            Act::Fill(t) => self.open_bar(&t),
            Act::Run(line) => self.exec(&line),
            Act::Cd(d) => self.change_dir(d),
        }
    }

    fn bar_key(&mut self, k: KeyEvent) {
        let Overlay::Bar(sel) = self.overlay else { return };
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let (_, list) = self.suggestions();
        let n = list.len();
        match k.code {
            KeyCode::Esc => { self.overlay = Overlay::None; self.preview = None; self.input.clear(); self.cur = 0; }
            KeyCode::Char('c') if ctrl => { self.overlay = Overlay::None; self.preview = None; self.input.clear(); self.cur = 0; }
            KeyCode::Up | KeyCode::BackTab => { if n > 0 { self.overlay = Overlay::Bar((sel + n - 1) % n); } }
            KeyCode::Down => { if n > 0 { self.overlay = Overlay::Bar((sel + 1) % n); } }
            KeyCode::Char('p') if ctrl => { if n > 0 { self.overlay = Overlay::Bar((sel + n - 1) % n); } }
            KeyCode::Char('n') if ctrl => { if n > 0 { self.overlay = Overlay::Bar((sel + 1) % n); } }
            KeyCode::Tab => { if let Some(s) = list.get(sel) { let a = s.action.clone(); self.apply_fill(&a); self.overlay = Overlay::Bar(0); } }
            KeyCode::Enter => {
                // a typed line with its own words (e.g. "add qwen qwen") runs as typed
                let typed_more = matches!(list.get(sel), Some(Sugg { action: Act::Run(l), .. }) if self.input.trim().len() > l.len());
                match list.get(sel).filter(|s| !s.disabled && !typed_more) {
                    Some(s) => { let a = s.action.clone(); self.run_act(a); }
                    None => {
                        let line = std::mem::take(&mut self.input);
                        self.cur = 0;
                        self.overlay = Overlay::None;
                        self.preview = None;
                        self.exec(&line);
                    }
                }
                return;
            }
            KeyCode::Backspace if self.input.is_empty() => { self.overlay = Overlay::None; self.preview = None; return; }
            _ => {
                if self.edit_input(&k) { self.overlay = Overlay::Bar(0); }
            }
        }
        self.update_preview();
    }

    fn resume_key(&mut self, k: KeyEvent) {
        let count = self.resume_matches().len();
        let pick = self.resume_matches().get(match &self.overlay { Overlay::Resume(r) => r.sel, _ => 0 }).map(|e| (*e).clone());
        let Overlay::Resume(r) = &mut self.overlay else { return };
        match k.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => self.overlay = Overlay::None,
            KeyCode::Up => r.sel = r.sel.saturating_sub(1),
            KeyCode::Down => r.sel = (r.sel + 1).min(count.saturating_sub(1)),
            KeyCode::Tab => { let (f, w) = (r.filter.clone(), !r.wide); self.open_resume(f, w); }
            KeyCode::Backspace => { r.filter.pop(); r.sel = 0; }
            KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => { r.filter.push(c); r.sel = 0; }
            KeyCode::Enter => {
                self.overlay = Overlay::None;
                if let Some(e) = pick {
                    let Some(agent) = agents::by_id(&self.agents, &e.cli).cloned() else { return };
                    let line = agent.command("", self.cfg.skip, Some(&e.id));
                    let dir = PathBuf::from(&e.cwd);
                    let dir = if dir.is_dir() { dir } else { self.cwd.clone() };
                    self.open(agent, dir, line, None);
                }
            }
            _ => {}
        }
    }

    fn picker_key(&mut self, k: KeyEvent) {
        let count = self.picker_items().len();
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Overlay::Picker(p) = &mut self.overlay else { return };
        match k.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Char('c') if ctrl => self.overlay = Overlay::None,
            KeyCode::Up => p.sel = p.sel.saturating_sub(1),
            KeyCode::Down => p.sel = (p.sel + 1).min(count),
            KeyCode::Enter => {
                let i = p.sel;
                if i >= count { self.open_add(); } else { self.pick(i); }
            }
            KeyCode::Char(c @ '1'..='9') if p.query.is_empty() => { let i = c as usize - '1' as usize; self.pick(i); }
            KeyCode::Char('+') if p.query.is_empty() => self.open_add(),
            KeyCode::Tab => self.set_overlay(Overlay::Folders(0, true)),
            KeyCode::Backspace => { p.query.pop(); p.sel = 0; }
            KeyCode::Char(c) if !ctrl => { p.query.push(c); p.sel = 0; }
            _ => {}
        }
    }

    fn addcli_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let Overlay::AddCli(f) = &mut self.overlay else { return };
        match k.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Char('c') if ctrl => self.overlay = Overlay::None,
            KeyCode::Tab | KeyCode::Down | KeyCode::Up => f.field = 1 - f.field,
            KeyCode::Backspace => { if f.field == 0 { f.name.pop(); } else { f.command.pop(); } }
            KeyCode::Char(c) if !ctrl => {
                if f.field == 0 {
                    // the command follows the name until you edit it yourself
                    let follows = f.command.is_empty() || f.command == agents::slug(&f.name);
                    f.name.push(c);
                    if follows { f.command = agents::slug(&f.name); }
                } else {
                    f.command.push(c);
                }
            }
            KeyCode::Enter => {
                if f.field == 0 { f.field = 1; return; }
                let (n, c) = (f.name.trim().to_string(), f.command.trim().to_string());
                if n.is_empty() || c.is_empty() { self.say("Give it a name and a command", true); return; }
                self.add_cli(&n, &c);
            }
            _ => {}
        }
    }

    fn folders_key(&mut self, k: KeyEvent) {
        let items = self.folder_items();
        let Overlay::Folders(sel, back) = &mut self.overlay else { return };
        let back = *back;
        match k.code {
            KeyCode::Esc => if back { self.open_picker() } else { self.overlay = Overlay::None },
            KeyCode::Up => *sel = sel.saturating_sub(1),
            KeyCode::Down => *sel = (*sel + 1).min(items.len().saturating_sub(1)),
            KeyCode::Char(c @ '1'..='9') => *sel = (c as usize - '1' as usize).min(items.len().saturating_sub(1)),
            KeyCode::Enter => {
                let dir = PathBuf::from(&items[*sel]);
                self.change_dir(dir);
                if back { self.open_picker(); }
            }
            _ => {}
        }
    }

    pub fn on_paste(&mut self, text: &str) {
        match &mut self.overlay {
            Overlay::Resume(r) => { r.filter.push_str(text.trim()); return; }
            Overlay::Picker(p) => { p.query.push_str(text.trim()); return; }
            Overlay::AddCli(f) => { if f.field == 0 { f.name.push_str(text.trim()) } else { f.command.push_str(text.trim()) } return; }
            _ => {}
        }
        if self.showing_home() || matches!(self.overlay, Overlay::Bar(_)) {
            let clean = text.replace(['\n', '\r'], " ");
            let mut v: Vec<char> = self.input.chars().collect();
            for (i, c) in clean.chars().enumerate() { v.insert(self.cur + i, c); }
            self.cur += clean.chars().count();
            self.input = v.into_iter().collect();
        } else if let Some(id) = self.focused() {
            if let Some(t) = self.tab_mut(id) { t.paste(text); }
        }
    }

    // ---------- mouse ----------

    fn pane_at(&self, x: u16, y: u16) -> Option<&PaneView> {
        self.panes.iter().find(|p| inside(p.rect, x, y))
    }

    pub fn hover(&self) -> Option<(Rect, &Hit)> {
        let (x, y) = self.mouse?;
        self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).map(|(r, h)| (*r, h))
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        let (x, y) = (m.column, m.row);
        self.mouse = Some((x, y));
        let hit = self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).map(|(_, h)| h.clone());
        let panel_open = !matches!(self.overlay, Overlay::None);
        if panel_open && !matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) {
            let down = m.kind == MouseEventKind::ScrollDown;
            if matches!(m.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) {
                match &mut self.overlay {
                    Overlay::Resume(r) => r.sel = if down { r.sel + 1 } else { r.sel.saturating_sub(1) },
                    Overlay::Picker(p) => p.sel = if down { p.sel + 1 } else { p.sel.saturating_sub(1) },
                    Overlay::Bar(s) => *s = if down { *s + 1 } else { s.saturating_sub(1) },
                    _ => {}
                }
            }
            // hovering a setup row previews it
            if let (Some(Hit::SetupRow(i)), Overlay::Setup(step, _)) = (&hit, &self.overlay) {
                let (step, i) = (*step, *i);
                self.setup_select(step, i);
            }
            return;
        }
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(h) = hit {
                    self.click(h, x, y);
                    return;
                }
                if panel_open {
                    if !matches!(self.overlay, Overlay::Setup(..)) { self.overlay = Overlay::None; self.preview = None; }
                    return;
                }
                if let Some(d) = self.dividers.iter().find(|d| inside(grow(d.rect, d.dir), x, y)) {
                    self.drag = Some(Drag::Divider { path: d.path.clone(), dir: d.dir, parent: d.parent });
                    return;
                }
                if let Some(p) = self.pane_at(x, y) {
                    let (id, content) = (p.id, p.content);
                    self.focus(id);
                    self.forward_mouse(id, content, m);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => match &mut self.drag {
                Some(Drag::Tab { start, at, moved, .. }) => {
                    *at = (x, y);
                    if (x as i32 - start.0 as i32).abs() + (y as i32 - start.1 as i32).abs() > 1 { *moved = true; }
                }
                Some(Drag::Divider { path, dir, parent }) => {
                    let ratio = match dir {
                        Dir::Row => (x.saturating_sub(parent.x)) as f32 / parent.width.max(1) as f32,
                        Dir::Col => (y.saturating_sub(parent.y)) as f32 / parent.height.max(1) as f32,
                    };
                    let path = path.clone();
                    if let Some(w) = self.spaces.get_mut(self.active_ws) {
                        w.custom = true;
                        if let Some(tree) = w.tree.as_mut() { tree.set_ratio(&path, ratio); }
                    }
                }
                None => if let Some(id) = self.focused() {
                    if let Some(c) = self.panes.iter().find(|p| p.id == id).map(|p| p.content) { self.forward_mouse(id, c, m); }
                },
            },
            MouseEventKind::Up(MouseButton::Left) => match self.drag.take() {
                Some(Drag::Tab { id, moved: false, .. }) => self.focus(id),
                Some(Drag::Tab { id, at, .. }) => self.drop_tab(id, at.0, at.1),
                Some(Drag::Divider { .. }) => {}
                None => if let Some(id) = self.focused() {
                    if let Some(c) = self.panes.iter().find(|p| p.id == id).map(|p| p.content) { self.forward_mouse(id, c, m); }
                },
            },
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if let Some(p) = self.pane_at(x, y) {
                    let (id, content) = (p.id, p.content);
                    if !self.forward_mouse(id, content, m) {
                        if let Some(t) = self.tab_mut(id) { t.scroll(if m.kind == MouseEventKind::ScrollUp { 3 } else { -3 }); }
                    }
                }
            }
            _ => {}
        }
    }

    fn click(&mut self, hit: Hit, x: u16, y: u16) {
        match hit {
            Hit::Session(i) => { self.switch_ws(i); if matches!(self.overlay, Overlay::Drawer) { self.overlay = Overlay::None; } }
            Hit::CloseSession(i) => self.close_session(i),
            Hit::NewSession => { self.new_session(); self.open_picker(); }
            Hit::WsStep(d) => {
                let n = self.spaces.len() as isize;
                if n > 0 { self.switch_ws(((self.active_ws as isize + d).rem_euclid(n)) as usize); }
            }
            Hit::Pane(id) => {
                self.focus(id);
                if matches!(self.overlay, Overlay::Drawer) { self.overlay = Overlay::None; }
                self.drag = Some(Drag::Tab { id, start: (x, y), at: (x, y), moved: false });
            }
            Hit::Zoom(id) => { self.focus(id); self.zoom_toggle(); }
            Hit::Close(id) => self.close(id),
            Hit::Rotate(id) => self.rotate(id),
            Hit::NewTerminal => self.open_picker(),
            Hit::AddTerminal(wi) => { self.switch_ws(wi); self.open_picker(); }
            Hit::Resume => self.open_resume(String::new(), false),
            Hit::Help => self.set_overlay(Overlay::Help),
            Hit::Bar => self.open_bar(""),
            Hit::Sidebar => {
                if self.cfg.sidebar && !matches!(self.overlay, Overlay::Drawer) && crate::ui::sidebar_docked(self) {
                    self.cfg.sidebar = false;
                } else if matches!(self.overlay, Overlay::Drawer) {
                    self.overlay = Overlay::None;
                } else if !crate::ui::sidebar_fits(self) {
                    self.set_overlay(Overlay::Drawer);
                } else {
                    self.cfg.sidebar = true;
                }
            }
            Hit::Folders => self.set_overlay(Overlay::Folders(0, false)),
            Hit::Run(line) => { self.input.clear(); self.cur = 0; self.exec(&line); }
            Hit::ResumeRow(i) => {
                if let Overlay::Resume(r) = &mut self.overlay { r.sel = i; }
                self.resume_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
            Hit::FolderRow(i) => {
                let back = matches!(self.overlay, Overlay::Folders(_, true));
                let items = self.folder_items();
                if let Some(d) = items.get(i) { self.change_dir(PathBuf::from(d)); }
                if back { self.open_picker(); }
            }
            Hit::PickRow(i) => self.pick(i),
            Hit::PickAdd => self.open_add(),
            Hit::PickFolder => self.set_overlay(Overlay::Folders(0, true)),
            Hit::ToggleSkip => self.toggle_skip(None),
            Hit::Home => self.go_home(),
            Hit::BarRow(i) => {
                let (_, list) = self.suggestions();
                if let Some(s) = list.get(i).filter(|s| !s.disabled) { let a = s.action.clone(); self.run_act(a); }
            }
            Hit::SetupRow(i) => if let Overlay::Setup(step, _) = self.overlay { self.setup_choose(step, i) },
            Hit::AddField(i) => if let Overlay::AddCli(f) = &mut self.overlay { f.field = i },
            Hit::AddSave => {
                if let Overlay::AddCli(f) = &mut self.overlay { f.field = 1; }
                self.addcli_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
            Hit::Block => {}
            Hit::Dismiss => { self.overlay = Overlay::None; self.preview = None; }
        }
        self.cfg.save();
    }

    /// Where a dragged pane would land: (target pane, side, zone to highlight).
    pub fn drop_target(&self, id: u64, x: u16, y: u16) -> Option<(u64, Side, Rect)> {
        let p = self.pane_at(x, y)?;
        if p.id == id {
            return None;
        }
        let side = layout::drop_side(p.rect, x, y);
        Some((p.id, side, layout::zone(p.rect, side)))
    }

    fn drop_tab(&mut self, id: u64, x: u16, y: u16) {
        // dropped on a workspace (tab or sidebar row): move it there
        if let Some(Hit::Session(wi)) = self.hits.iter().rev().find(|(r, _)| inside(*r, x, y)).map(|(_, h)| h.clone()) {
            if self.ws_of(id) != Some(wi) && wi < self.spaces.len() {
                self.detach(id);
                let w = &mut self.spaces[wi];
                w.tree = Some(match w.tree.take() {
                    None => Node::Leaf(id),
                    Some(t) => t.insert(w.focus, id, Side::Right),
                });
                w.focus = id;
                self.active_ws = wi;
                self.home = false;
            }
            return;
        }
        if self.showing_home() { return; }
        let Some((target, side, _)) = self.drop_target(id, x, y) else { return };
        let same = self.ws_of(id) == Some(self.active_ws);
        if let Some(w) = self.spaces.get_mut(self.active_ws) { w.custom = true; }
        if side == Side::Center && same {
            let w = &mut self.spaces[self.active_ws];
            w.tree = w.tree.take().map(|t| t.swap(id, target));
        } else {
            self.detach(id);
            let Some(wi) = self.ws_of(target) else { return };
            let w = &mut self.spaces[wi];
            let side = if side == Side::Center { Side::Right } else { side };
            w.tree = w.tree.take().map(|t| t.insert(target, id, side));
            w.zoom = false;
            self.active_ws = wi;
        }
        self.focus(id);
    }

    /// Hand a mouse event to the agent when it asked for mouse reporting. Returns whether it did.
    fn forward_mouse(&mut self, id: u64, content: Rect, m: MouseEvent) -> bool {
        let Some(t) = self.tab_mut(id) else { return false };
        let screen = t.parser.screen();
        let mode = screen.mouse_protocol_mode();
        if mode == vt100::MouseProtocolMode::None || !inside(content, m.column, m.row) {
            return false;
        }
        let (cx, cy) = (m.column - content.x + 1, m.row - content.y + 1);
        let (button, release) = match m.kind {
            MouseEventKind::Down(b) => (button_code(b), false),
            MouseEventKind::Up(b) => {
                if mode == vt100::MouseProtocolMode::Press { return true; }
                (button_code(b), true)
            }
            MouseEventKind::Drag(b) => {
                if !matches!(mode, vt100::MouseProtocolMode::ButtonMotion | vt100::MouseProtocolMode::AnyMotion) { return true; }
                (button_code(b) + 32, false)
            }
            MouseEventKind::ScrollUp => (64, false),
            MouseEventKind::ScrollDown => (65, false),
            _ => return false,
        };
        let bytes = match screen.mouse_protocol_encoding() {
            vt100::MouseProtocolEncoding::Sgr => format!("\x1b[<{button};{cx};{cy}{}", if release { 'm' } else { 'M' }).into_bytes(),
            _ => {
                let b = if release { 3 } else { button };
                vec![27, b'[', b'M', (32 + b) as u8, (32 + cx.min(223)) as u8, (32 + cy.min(223)) as u8]
            }
        };
        t.write(&bytes);
        true
    }
}

fn button_code(b: MouseButton) -> u16 {
    match b { MouseButton::Left => 0, MouseButton::Middle => 1, MouseButton::Right => 2 }
}

pub fn inside(r: Rect, x: u16, y: u16) -> bool {
    x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
}

/// Dividers are one cell wide; give the mouse a little more to grab.
pub fn grow(r: Rect, dir: Dir) -> Rect {
    match dir {
        Dir::Row => Rect { x: r.x.saturating_sub(1), width: r.width + 2, ..r },
        Dir::Col => Rect { y: r.y.saturating_sub(1), height: r.height + 2, ..r },
    }
}

pub fn folder_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string_lossy().to_string())
}

pub fn pretty(p: &Path) -> String {
    let home = crate::os::home().to_string_lossy().to_string();
    let s = p.to_string_lossy();
    if !home.is_empty() && home.len() > 1 && s.starts_with(&home) { format!("~{}", &s[home.len()..]) } else { s.to_string() }
}
