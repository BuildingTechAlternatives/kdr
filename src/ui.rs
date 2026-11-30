//! kdr drawing. Every colour comes from the theme. Every terminal sits in its own frame;
//! workspaces sit at the top and in the sidebar; everything you can click lights up.

use crate::app::{folder_name, inside, pretty, Act, App, Drag, Hit, Overlay, INTRO_SECS};
use crate::art;
use crate::layout::{Dir, Side};
use crate::tab::Status;
use crate::theme::{self, mix, Theme};
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Widget};
use ratatui::Frame;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const SIDEBAR_W: u16 = 30;
/// Below this width the sidebar becomes a drawer you open with ≡.
const SIDEBAR_FITS: u16 = 112;
static SCREEN_W: AtomicU16 = AtomicU16::new(120);

pub fn sidebar_fits(_app: &App) -> bool {
    SCREEN_W.load(Ordering::Relaxed) >= SIDEBAR_FITS
}

pub fn sidebar_docked(app: &App) -> bool {
    app.cfg.sidebar && sidebar_fits(app)
}

/// The auto-mode bolt. A text glyph on purpose: terminals draw ⚡ as a colour emoji
/// that ignores the theme, so it could never turn grey.
pub const BOLT: &str = "ϟ";
/// Auto mode on: the same yellow in every theme.
const BOLT_ON: Color = Color::Rgb(0xfa, 0xcc, 0x15);

fn st(c: Color) -> Style { Style::default().fg(c) }
fn bold(c: Color) -> Style { Style::default().fg(c).add_modifier(Modifier::BOLD) }
fn on(fg: Color, bg: Color) -> Style { Style::default().fg(fg).bg(bg) }

/// Write text clipped to `max` columns; returns the column after it.
fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, style: Style, max: u16) -> u16 {
    if max == 0 || y >= buf.area.bottom() || x >= buf.area.right() { return x; }
    let max = max.min(buf.area.right() - x);
    buf.set_stringn(x, y, text, max as usize, style).0
}

fn width(s: &str) -> u16 { ratatui::text::Line::raw(s).width() as u16 }

fn fill(buf: &mut Buffer, r: Rect, bg: Color) {
    let r = r.intersection(buf.area);
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            buf[(x, y)].set_symbol(" ").set_style(Style::default().bg(bg).fg(Color::Reset));
        }
    }
}

fn hit(app: &mut App, x: u16, y: u16, w: u16, h: u16, what: Hit) {
    app.hits.push((Rect { x, y, width: w, height: h }, what));
}

/// A clickable label; returns the column after it.
fn button(buf: &mut Buffer, app: &mut App, x: u16, y: u16, text: &str, style: Style, what: Hit) -> u16 {
    let nx = put(buf, x, y, text, style, width(text));
    hit(app, x, y, nx.saturating_sub(x), 1, what);
    nx
}

/// (symbol, colour, words) for a terminal's state: blue working, orange asking, green idle.
pub fn status_look(s: Status, t: f32, th: &Theme, fx: bool) -> (&'static str, Color, &'static str) {
    match s {
        Status::Starting => ("○", th.subtle, "starting"),
        Status::Working => (if fx { art::spinner(t) } else { "●" }, th.working, "working"),
        Status::Waiting => ("●", if fx { mix(th.warning, th.bg, ((t * 3.0).sin() * 0.5 + 0.5) * 0.45) } else { th.warning }, "needs you"),
        Status::Idle => ("●", th.success, "idle"),
        Status::Exited => ("○", th.subtle, "exited"),
    }
}

pub fn draw(f: &mut Frame, app: &mut App) -> &'static str {
    let area = f.area();
    SCREEN_W.store(area.width, Ordering::Relaxed);
    let t = app.elapsed();
    app.hits.clear();
    let th = app.th().clone();
    if th.bg != Color::Reset { fill(f.buffer_mut(), area, th.bg); }
    if area.height < 8 || area.width < 44 {
        put(f.buffer_mut(), 1, 0, "kdr · make the window a little bigger", st(th.muted), area.width);
        return "default";
    }
    let top = Rect { height: 1, ..area };
    let bottom = Rect { y: area.bottom() - 1, height: 1, ..area };
    let body = Rect { y: area.y + 1, height: area.height - 2, ..area };
    let docked = sidebar_docked(app);
    let side_w = if docked { SIDEBAR_W } else { 0 };
    let side = Rect { width: side_w, ..body };
    let stage = Rect { x: body.x + side_w, width: body.width - side_w, ..body };
    app.fit(stage);

    let buf = f.buffer_mut();
    draw_top(buf, app, &th, top, t);
    if docked {
        draw_sidebar(buf, app, &th, side, t);
    }
    let mut cursor = if app.showing_home() { draw_home(buf, app, &th, stage, t) } else { draw_panes(buf, app, &th, t) };
    if app.cfg.effects { ink_wipe(buf, app, &th, stage, &mut cursor); }
    draw_status(buf, app, &th, bottom);

    let modal = !matches!(app.overlay, Overlay::None | Overlay::Bar(_) | Overlay::Drawer);
    if !matches!(app.overlay, Overlay::None) {
        hit(app, area.x, area.y, area.width, area.height, Hit::Dismiss);
    }
    if modal { dim(buf, &th, area, 0.55); }
    match &app.overlay {
        Overlay::Bar(sel) => { let s = *sel; cursor = draw_bar(buf, app, &th, area, s) }
        Overlay::Resume(_) => { cursor = None; draw_resume(buf, app, &th, area, t) }
        Overlay::Folders(sel, _) => { cursor = None; let s = *sel; draw_folders(buf, app, &th, area, s) }
        Overlay::Picker(_) => { cursor = None; draw_picker(buf, app, &th, area) }
        Overlay::AddCli(_) => cursor = draw_add(buf, app, &th, area),
        Overlay::Setup(step, sel) => { cursor = None; let (a, b) = (*step, *sel); draw_setup(buf, app, &th, area, a, b, t) }
        Overlay::Drawer => {
            cursor = None;
            let r = Rect { width: SIDEBAR_W.min(area.width), ..body };
            fill(buf, r, th.surface);
            hit(app, r.x, r.y, r.width, r.height, Hit::Block);
            draw_sidebar(buf, app, &th, r, t);
        }
        Overlay::Help => { cursor = None; draw_help(buf, app, &th, area) }
        Overlay::None => {}
    }
    draw_drag(buf, app, &th);
    let shape = draw_hover(buf, app, &th);
    if let Some((x, y)) = cursor {
        f.set_cursor_position(Position::new(x, y));
    }
    shape
}

/// Lower the contrast of everything below a modal panel.
fn dim(buf: &mut Buffer, th: &Theme, r: Rect, k: f32) {
    if !matches!(th.bg, Color::Rgb(..)) { return; }
    for y in r.y..r.bottom() {
        for x in r.x..r.right() {
            let c = &mut buf[(x, y)];
            let fg = if c.fg == Color::Reset { th.text } else { c.fg };
            let bg = if c.bg == Color::Reset { th.bg } else { c.bg };
            c.fg = mix(fg, th.bg, k);
            c.bg = mix(bg, th.bg, k * 0.6);
        }
    }
}

/// Paint the button under the pointer; returns the pointer shape (OSC 22).
fn draw_hover(buf: &mut Buffer, app: &App, th: &Theme) -> &'static str {
    match &app.drag {
        Some(Drag::Divider { dir: Dir::Row, .. }) => return "ew-resize",
        Some(Drag::Divider { .. }) => return "ns-resize",
        Some(Drag::Tab { .. }) => return "grabbing",
        None => {}
    }
    let Some((x, y)) = app.mouse else { return "default" };
    if matches!(app.overlay, Overlay::None) {
        if let Some(d) = app.dividers.iter().find(|d| inside(crate::app::grow(d.rect, d.dir), x, y)) {
            let r = d.rect.intersection(buf.area);
            let sym = if d.dir == Dir::Row { "│" } else { "─" };
            for yy in r.y..r.bottom() { for xx in r.x..r.right() { buf[(xx, yy)].set_symbol(sym).set_fg(th.accent); } }
            return if d.dir == Dir::Row { "ew-resize" } else { "ns-resize" };
        }
    }
    let Some((r, h)) = app.hover() else { return "default" };
    if matches!(h, Hit::Pane(_)) { return "grab"; }
    if !h.hoverable() { return "default"; }
    let r = r.intersection(buf.area);
    let danger = matches!(h, Hit::Close(_) | Hit::CloseSession(_));
    let row = matches!(h, Hit::PickRow(_) | Hit::BarRow(_) | Hit::ResumeRow(_) | Hit::FolderRow(_) | Hit::SetupRow(_) | Hit::Run(_));
    for yy in r.y..r.bottom() {
        for xx in r.x..r.right() {
            let c = &mut buf[(xx, yy)];
            c.set_bg(if danger { th.error } else { th.element });
            if danger { c.set_fg(th.on_accent); } else if !row { c.set_fg(th.accent); }
        }
    }
    "pointer"
}

// ---------- top bar ----------

fn short_path(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max || max < 2 { return s.to_string(); }
    let tail: String = s.chars().skip(n - (max - 1)).collect();
    format!("…{tail}")
}

fn draw_top(buf: &mut Buffer, app: &mut App, th: &Theme, r: Rect, t: f32) {
    let docked = sidebar_docked(app);
    let mut x = button(buf, app, r.x, r.y, " ≡ ", st(if docked { th.accent } else { th.muted }), Hit::Sidebar);
    x = put(buf, x, r.y, "◆", bold(th.accent), 1) + 1;
    x = put(buf, x, r.y, "kdr", bold(th.text), 3) + 2;

    // right side: folder, branch, + terminal, help
    let mut items: Vec<(String, Style, Option<Hit>)> = Vec::new();
    // always there: yellow while new agents skip permission prompts, grey when they ask
    items.push((if app.cfg.skip { format!(" {BOLT} auto ") } else { format!(" {BOLT} ask ") },
        if app.cfg.skip { on(BOLT_ON, th.element).add_modifier(Modifier::BOLD) } else { st(th.muted) }, Some(Hit::ToggleSkip)));
    items.push((format!(" {} ", short_path(&pretty(&app.cwd), 28)), st(th.muted), Some(Hit::Folders)));
    if !app.branch.is_empty() { items.push((format!("⎇ {} ", app.branch), st(th.subtle), None)); }
    items.push((" + terminal ".into(), Style::default().fg(th.on_accent).bg(th.accent).add_modifier(Modifier::BOLD), Some(Hit::NewTerminal)));
    items.push((" ? ".into(), st(th.muted), Some(Hit::Help)));
    let total = |v: &Vec<(String, Style, Option<Hit>)>| v.iter().map(|(s, _, _)| width(s)).sum::<u16>() + v.len() as u16;
    // folder and branch give way first when space runs out
    while r.right().saturating_sub(total(&items) + 1) < x + 22 && items.len() > 2 {
        match items.iter().position(|(_, _, h)| h.is_none() || matches!(h, Some(Hit::Folders))) {
            Some(i) => { items.remove(i); }
            None => break,
        }
    }
    let limit = r.right().saturating_sub(total(&items) + 1);
    let mut bx = limit + 1;
    for (label, style, what) in items {
        bx = match what {
            Some(h) => button(buf, app, bx, r.y, &label, style, h),
            None => put(buf, bx, r.y, &label, style, width(&label)),
        } + 1;
    }

    // the home workspace is permanent and always first
    let at_home = app.home || app.spaces.is_empty();
    let hbg = if at_home { th.element } else { th.bg };
    x = button(buf, app, x, r.y, " ⌂ home ", on(if at_home { th.accent } else { th.muted }, hbg).add_modifier(if at_home { Modifier::BOLD } else { Modifier::empty() }), Hit::Home) + 1;

    // workspaces: pills when they fit, otherwise a compact ‹ name 2/3 › switcher
    let mut pills: Vec<(String, usize, bool)> = Vec::new();
    for wi in 0..app.spaces.len() {
        let leaves = app.spaces[wi].tree.as_ref().map(|t| t.leaves()).unwrap_or_default();
        let (mut waiting, mut working) = (0, false);
        for id in leaves {
            if let Some(tb) = app.tab_mut(id) {
                match tb.status() { Status::Waiting => waiting += 1, Status::Working => working = true, _ => {} }
            }
        }
        pills.push((app.spaces[wi].name.clone(), waiting, working));
    }
    let need: u16 = pills.iter().map(|(n, w, _)| width(&short_path(n, 18)) + 9 + if *w > 0 { 3 } else { 0 }).sum::<u16>() + 4;
    if x + need <= limit || pills.len() <= 1 {
        for (wi, (name, waiting, working)) in pills.into_iter().enumerate() {
            let active = wi == app.active_ws && !app.home;
            let bg = if active { th.element } else { th.bg };
            let start = x;
            x = put(buf, x, r.y, &format!(" {} ", wi + 1), on(if active { th.accent } else { th.subtle }, bg).add_modifier(Modifier::BOLD), 4);
            x = put(buf, x, r.y, &short_path(&name, 18), on(if active { th.text } else { th.muted }, bg).add_modifier(if active { Modifier::BOLD } else { Modifier::empty() }), 18);
            if working { x = put(buf, x, r.y, &format!(" {}", if app.cfg.effects { art::spinner(t) } else { "●" }), on(th.working, bg), 2); }
            if waiting > 0 { x = put(buf, x, r.y, &format!(" ●{waiting}"), on(th.warning, bg).add_modifier(Modifier::BOLD), 4); }
            x = put(buf, x, r.y, " ", on(th.text, bg), 1);
            hit(app, start, r.y, x - start, 1, Hit::Session(wi));
            x = button(buf, app, x, r.y, "× ", on(th.subtle, bg), Hit::CloseSession(wi)) + 1;
            if x + 4 >= limit { break; }
        }
    } else {
        let wi = app.active_ws.min(pills.len() - 1);
        let waiting_all: usize = pills.iter().map(|p| p.1).sum();
        x = button(buf, app, x, r.y, " ‹ ", st(th.muted), Hit::WsStep(-1));
        let label = format!(" {} {}/{} ", short_path(&pills[wi].0, 14), wi + 1, pills.len());
        let start = x;
        x = put(buf, x, r.y, &label, on(th.text, th.element).add_modifier(Modifier::BOLD), 22);
        hit(app, start, r.y, x - start, 1, Hit::Session(wi));
        x = button(buf, app, x, r.y, " › ", st(th.muted), Hit::WsStep(1));
        if waiting_all > 0 { x = put(buf, x, r.y, &format!("●{waiting_all} "), bold(th.warning), 4); }
    }
    if x + 3 < limit {
        button(buf, app, x, r.y, " + ", bold(th.accent), Hit::NewSession);
    }
}

// ---------- sidebar: what needs you, then workspaces and their terminals ----------

fn draw_sidebar(buf: &mut Buffer, app: &mut App, th: &Theme, r: Rect, t: f32) {
    let w = r.width.saturating_sub(2);
    let mut y = r.y + 1;
    let focused = app.focused();
    let fx = app.cfg.effects;

    // agents waiting for an answer, from every workspace
    let waiting = app.waiting();
    if !waiting.is_empty() {
        put(buf, r.x + 2, y, &format!("NEEDS YOU  {}", waiting.len()), bold(th.warning), w);
        y += 1;
        for (wi, id) in waiting.iter().take(5) {
            let Some(tab) = app.tab(*id) else { continue };
            let (glyph, color, name) = (tab.agent.glyph.clone(), tab.agent.color, tab.agent.name.clone());
            let ws = app.spaces.get(*wi).map(|s| s.name.clone()).unwrap_or_default();
            let pulse = if fx { mix(th.warning, th.bg, ((t * 3.0).sin() * 0.5 + 0.5) * 0.45) } else { th.warning };
            let mut x = put(buf, r.x + 2, y, "●", st(pulse), 1) + 1;
            x = put(buf, x, y, &glyph, st(if th.agent_colors { color } else { th.text }), 2) + 1;
            x = put(buf, x, y, &name, bold(th.text), r.right().saturating_sub(x + 2));
            put(buf, x + 1, y, &short_path(&ws, 10), st(th.subtle), r.right().saturating_sub(x + 3));
            hit(app, r.x, y, r.width.saturating_sub(1), 1, Hit::Pane(*id));
            y += 1;
        }
        y += 1;
    }

    put(buf, r.x + 2, y, "WORKSPACES", bold(th.subtle), 12);
    button(buf, app, r.right().saturating_sub(5), y, " + ", bold(th.accent), Hit::NewSession);
    y += 2;
    let at_home = app.home || app.spaces.is_empty();
    if at_home {
        for cx in r.x..r.right().saturating_sub(1) { buf[(cx, y)].set_bg(th.element); }
    }
    let x = put(buf, r.x + 1, y, "⌂ ", st(if at_home { th.accent } else { th.subtle }), 2);
    put(buf, x, y, "home", if at_home { bold(th.text) } else { st(th.muted) }, w.saturating_sub(4));
    hit(app, r.x, y, r.width.saturating_sub(1), 1, Hit::Home);
    y += 2;
    if app.spaces.is_empty() {
        put(buf, r.x + 2, y, "nothing open yet", st(th.subtle), w);
        button(buf, app, r.x + 2, y + 1, "+ start an agent", st(th.accent), Hit::NewTerminal);
    }
    let bottom_reserve = 5;
    for wi in 0..app.spaces.len() {
        if y + 2 >= r.bottom().saturating_sub(bottom_reserve) { put(buf, r.x + 2, y, "…", st(th.subtle), 2); break; }
        let active = wi == app.active_ws && !app.home;
        let name = app.spaces[wi].name.clone();
        let leaves = app.spaces[wi].tree.as_ref().map(|t| t.leaves()).unwrap_or_default();
        if active {
            for cx in r.x..r.right().saturating_sub(1) { buf[(cx, y)].set_bg(th.element); }
        }
        let mut x = put(buf, r.x + 1, y, if active { "▾ " } else { "▸ " }, st(if active { th.accent } else { th.subtle }), 2);
        x = put(buf, x, y, &format!("{} ", wi + 1), st(th.subtle), 3);
        x = put(buf, x, y, &short_path(&name, 16), if active { bold(th.text) } else { st(th.muted) }, w.saturating_sub(8));
        put(buf, x + 1, y, &format!("{}", leaves.len()), st(th.subtle), 3);
        hit(app, r.x, y, r.width.saturating_sub(5), 1, Hit::Session(wi));
        button(buf, app, r.right().saturating_sub(4), y, " × ", st(th.subtle), Hit::CloseSession(wi));
        y += 1;
        if active || leaves.len() <= 3 {
            for id in leaves {
                if y + 1 >= r.bottom().saturating_sub(bottom_reserve) { break; }
                let Some(tab) = app.tab_mut(id) else { continue };
                let status = tab.status();
                let (mark, mcolor, words) = status_look(status, t, th, fx);
                let (glyph, gcolor, name, skip) = (tab.agent.glyph.clone(), tab.agent.color, tab.agent.name.clone(), tab.skip && !tab.agent.is_shell());
                let is_focus = focused == Some(id);
                if is_focus {
                    for cx in r.x + 2..r.right().saturating_sub(1) { buf[(cx, y)].set_bg(th.element); }
                    put(buf, r.x + 2, y, "▌", on(th.accent, th.element), 1);
                }
                // at a glance: state, agent, and what it is doing on the right
                let state = match status { Status::Waiting | Status::Exited => words, _ => "" };
                let sw = width(state);
                let right = r.right().saturating_sub(2);
                let mut x = put(buf, r.x + 4, y, mark, st(mcolor), 2) + 1;
                x = put(buf, x, y, &glyph, st(if th.agent_colors { gcolor } else { th.text }), 2) + 1;
                x = put(buf, x, y, &name, if is_focus { bold(th.text) } else { st(th.muted) }, right.saturating_sub(x + sw + 3));
                if skip { put(buf, x + 1, y, BOLT, st(BOLT_ON), 1); }
                if sw > 0 { put(buf, right.saturating_sub(sw), y, state, st(if status == Status::Waiting { th.warning } else { th.subtle }), sw); }
                // click focuses; drag drops it into a split, onto a terminal (swap) or another workspace
                hit(app, r.x + 2, y, r.width.saturating_sub(3), 1, Hit::Pane(id));
                y += 1;
            }
            button(buf, app, r.x + 4, y, "+ terminal", st(th.subtle), Hit::AddTerminal(wi));
            y += 1;
        }
        y += 1;
    }
    let mut y = r.bottom().saturating_sub(4);
    button(buf, app, r.x + 2, y, "↺ resume a session", st(th.muted), Hit::Resume);
    y += 1;
    button(buf, app, r.x + 2, y, "◐ theme & commands", st(th.muted), Hit::Bar);
    y += 1;
    button(buf, app, r.x + 2, y, "+ add your own CLI", st(th.muted), Hit::PickAdd);
}

// ---------- panes ----------

fn elapsed(s: u64) -> String {
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        _ => format!("{}h{}m", s / 3600, (s % 3600) / 60),
    }
}

fn draw_panes(buf: &mut Buffer, app: &mut App, th: &Theme, t: f32) -> Option<(u16, u16)> {
    let focused = app.focused();
    let no_overlay = matches!(app.overlay, Overlay::None);
    let fx = app.cfg.effects;
    let mut cursor = None;
    let views: Vec<(u64, Rect, Rect)> = app.panes.iter().map(|p| (p.id, p.rect, p.content)).collect();
    let multi = views.len() > 1;
    let order = app.ordered();
    let zoomed = app.spaces.get(app.active_ws).is_some_and(|w| w.zoom);
    let lifted = match app.drag { Some(Drag::Tab { id, moved: true, .. }) => Some(id), _ => None };
    for (id, rect, content) in views {
        let is_focus = focused == Some(id);
        let age = app.opened_at.get(&id).map(|t| t.elapsed().as_secs_f32()).unwrap_or(9.0);
        let parent = app.spaces.get(app.active_ws).and_then(|w| w.tree.as_ref()).and_then(|tr| tr.parent_dir(id));
        let index = order.iter().position(|x| *x == id).map(|i| i + 1).unwrap_or(1);
        let focus_k = if fx { (app.focus_at.elapsed().as_secs_f32() / 0.22).min(1.0).min(age / 0.45) } else { 1.0 };
        let Some(tab) = app.tab_mut(id) else { continue };
        let status = tab.status();
        let (mark, mcolor, words) = status_look(status, t, th, fx);
        let edge = if lifted == Some(id) { th.accent2 }
            else if is_focus { mix(th.border, th.accent, focus_k) }
            else if status == Status::Waiting { th.warning }
            else { th.border };
        if th.panel != th.bg && th.panel != Color::Reset { fill(buf, rect, th.panel); }
        Block::bordered().border_type(BorderType::Rounded).border_style(on(edge, th.bg)).render(rect, buf);

        // title: [n] icon name · title          ⠋ working · 3m  ⇅ ⤢ ×
        let mut buttons: Vec<(&str, Hit)> = Vec::new();
        if rect.width >= 34 {
            if let Some(d) = parent.filter(|_| !zoomed) { buttons.push((if d == Dir::Row { " ⇅ " } else { " ⇄ " }, Hit::Rotate(id))); }
            if multi || zoomed { buttons.push((if zoomed { " ⤡ " } else { " ⤢ " }, Hit::Zoom(id))); }
        }
        buttons.push((" × ", Hit::Close(id)));
        let bw: u16 = buttons.iter().map(|(s, _)| width(s)).sum();
        let mut bx = rect.right().saturating_sub(bw + 2);
        for (label, h) in buttons {
            bx = button(buf, app, bx, rect.y, label, on(if is_focus { th.muted } else { th.subtle }, th.bg), h);
        }
        let Some(tab) = app.tab(id) else { continue };
        let max_x = rect.right().saturating_sub(bw + 3);
        let since = tab.opened.elapsed().as_secs();
        let state = if status == Status::Working { format!(" {mark} {words} · {} ", elapsed(since)) } else { format!(" {mark} {words} ") };
        let sw = width(&state);
        let mut x = rect.x + 2;
        let pill_bg = if lifted == Some(id) { th.accent2 } else if is_focus { th.accent } else { th.element };
        x = put(buf, x, rect.y, &format!(" {index} "), Style::default().fg(if is_focus || lifted == Some(id) { th.on_accent } else { th.muted }).bg(pill_bg).add_modifier(Modifier::BOLD), 4);
        x = put(buf, x, rect.y, " ", on(th.text, th.bg), 1);
        x = put(buf, x, rect.y, &tab.agent.glyph, on(if th.agent_colors { tab.agent.color } else { th.text }, th.bg).add_modifier(Modifier::BOLD), 2);
        if tab.skip && !tab.agent.is_shell() {
            x = put(buf, x, rect.y, " ", on(th.text, th.bg), 1);
            x = put(buf, x, rect.y, BOLT, on(BOLT_ON, th.bg), 1);
        }
        let mut text = format!(" {}", tab.agent.name);
        let title = tab.title();
        if !title.is_empty() && !title.eq_ignore_ascii_case(&tab.agent.name) { text.push_str(" · "); text.push_str(&title); }
        let shown: String = if fx { text.chars().take(((age / 0.35).min(1.0) * text.chars().count() as f32).ceil() as usize).collect() } else { text };
        let room = max_x.saturating_sub(sw + x + 1);
        x = put(buf, x, rect.y, &shown, on(if is_focus { th.text } else { th.muted }, th.bg).add_modifier(if is_focus { Modifier::BOLD } else { Modifier::empty() }), room);
        put(buf, x, rect.y, " ", on(th.text, th.bg), 1);
        if max_x > x + sw + 1 {
            put(buf, max_x.saturating_sub(sw), rect.y, &state, on(mcolor, th.bg), sw);
        }
        hit(app, rect.x + 1, rect.y, max_x.saturating_sub(rect.x + 1), 1, Hit::Pane(id));

        let Some(tab) = app.tab(id) else { continue };
        if tab.masked() {
            let line = format!("{}  Starting {}…", if fx { art::spinner(t) } else { "○" }, tab.agent.name);
            let cy = content.y + content.height / 2;
            put(buf, content.x + content.width.saturating_sub(width(&line)) / 2, cy.saturating_sub(1), &line, st(th.text), content.width);
            let sub = "trusting this folder";
            put(buf, content.x + content.width.saturating_sub(width(sub)) / 2, cy, sub, st(th.subtle), content.width);
            continue;
        }
        let fade = if app.cfg.fade && multi && !is_focus { 0.32 } else { 0.0 };
        cursor = render_screen(buf, content, tab.parser.screen(), th, fade, is_focus && no_overlay).or(cursor);
        let sb = tab.parser.screen().scrollback();
        let exited = tab.exited;
        let agent_name = tab.agent.name.clone();
        if sb > 0 {
            let label = format!(" ↑ {sb} lines ");
            put(buf, rect.right().saturating_sub(width(&label) + 2), rect.bottom().saturating_sub(1), &label, bold(th.accent), 16);
            for yy in content.y..content.bottom() { buf[(rect.right() - 1, yy)].set_symbol("┃").set_fg(mix(th.accent, th.bg, 0.5)); }
        }
        if exited {
            let y = content.bottom().saturating_sub(1);
            fill(buf, Rect { x: content.x, y, width: content.width, height: 1 }, th.element);
            let mut x = put(buf, content.x + 1, y, &format!("{agent_name} exited"), on(th.muted, th.element), 30) + 2;
            x = put(buf, x, y, "enter", on(th.text, th.element).add_modifier(Modifier::BOLD), 5);
            x = put(buf, x, y, " restart  ", on(th.muted, th.element), 10);
            button(buf, app, x, y, "× close", on(th.text, th.element), Hit::Close(id));
        }
    }
    cursor
}

/// A terminal colour in this theme (indices 0–15 take the theme's palette).
fn tcolor(c: vt100::Color, th: &Theme, default: Color, fade: f32) -> Color {
    let base = match c {
        vt100::Color::Default => default,
        vt100::Color::Idx(i) if i < 16 => th.ansi.map(|p| p[i as usize]).unwrap_or(Color::Indexed(i)),
        vt100::Color::Idx(i) => if fade > 0.0 { theme::xterm256(i) } else { Color::Indexed(i) },
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    };
    if fade > 0.0 { mix(base, th.panel, fade) } else { base }
}

/// Copy a parsed terminal screen into the buffer. Returns the cursor position when shown.
fn render_screen(buf: &mut Buffer, area: Rect, screen: &vt100::Screen, th: &Theme, fade: f32, show_cursor: bool) -> Option<(u16, u16)> {
    let (rows, cols) = screen.size();
    let (h, w) = (rows.min(area.height), cols.min(area.width));
    for row in 0..h {
        let mut col = 0;
        while col < w {
            let Some(cell) = screen.cell(row, col) else { col += 1; continue };
            let (x, y) = (area.x + col, area.y + row);
            if cell.is_wide_continuation() { col += 1; continue; }
            let contents = cell.contents().to_string();
            let mut fg = tcolor(cell.fgcolor(), th, th.text, fade);
            let mut bg = tcolor(cell.bgcolor(), th, th.panel, 0.0);
            if cell.inverse() { std::mem::swap(&mut fg, &mut bg); }
            let mut style = Style::default().fg(fg).bg(bg);
            if cell.bold() { style = style.add_modifier(Modifier::BOLD); }
            if cell.italic() { style = style.add_modifier(Modifier::ITALIC); }
            if cell.underline() { style = style.add_modifier(Modifier::UNDERLINED); }
            let target = &mut buf[(x, y)];
            target.set_symbol(if contents.is_empty() { " " } else { &contents });
            target.set_style(style);
            if cell.is_wide() && col + 1 < w {
                buf[(x + 1, y)].set_symbol("");
                col += 2;
            } else {
                col += 1;
            }
        }
    }
    if show_cursor && !screen.hide_cursor() && screen.scrollback() == 0 {
        let (cr, cc) = screen.cursor_position();
        if cr < area.height && cc < area.width {
            return Some((area.x + cc, area.y + cr));
        }
    }
    None
}

/// Switching workspaces reveals the new one left to right behind a soft ink edge;
/// new terminals reveal the same way inside their own frame.
fn ink_wipe(buf: &mut Buffer, app: &App, th: &Theme, stage: Rect, cursor: &mut Option<(u16, u16)>) {
    let mut wipe = |r: Rect, k: f32, buf: &mut Buffer| {
        if k >= 1.0 { return; }
        let k = 1.0 - (1.0 - k).powi(3);
        let cut = r.x + (r.width as f32 * k) as u16;
        for y in r.y..r.bottom() {
            for x in cut..r.right() {
                buf[(x, y)].set_symbol(" ").set_style(Style::default().bg(th.bg));
            }
            if cut < r.right() {
                buf[(cut, y)].set_symbol("▏").set_fg(mix(th.accent, th.bg, k));
            }
        }
        if cursor.is_some_and(|(cx, cy)| cx >= cut && cy >= r.y && cy < r.bottom()) { *cursor = None; }
    };
    wipe(stage, app.switched_at.elapsed().as_secs_f32() / 0.26, buf);
    for p in &app.panes {
        if let Some(t) = app.opened_at.get(&p.id) {
            wipe(p.rect, t.elapsed().as_secs_f32() / 0.3, buf);
        }
    }
}

// ---------- start screen ----------

fn draw_home(buf: &mut Buffer, app: &mut App, th: &Theme, body: Rect, t: f32) -> Option<(u16, u16)> {
    let intro = app.intro_running();
    let scale = if body.height >= 40 { 0.9 } else if body.height >= 30 { 0.7 } else { 0.5 };
    let show_mark = body.height >= 22;
    let (mw, mh) = art::mark_size(scale);
    let w = 72.min(body.width.saturating_sub(6));
    let content_h = if show_mark { mh + 1 } else { 0 } + 14;
    let mut y = body.y + body.height.saturating_sub(content_h) / 2;
    let cx = body.x + body.width / 2;
    let tones = if th.bg == Color::Reset { [Color::Reset, Color::Indexed(7), Color::Indexed(8)] }
        else { [th.text, mix(th.text, th.bg, 0.45), mix(th.text, th.bg, 0.72)] };

    if show_mark {
        let at = if intro { t } else if app.cfg.effects { (t - INTRO_SECS).max(0.0) + 3.0 } else { 3.0 };
        let canvas = art::mark(scale, at, intro, tones);
        canvas.render(buf, cx.saturating_sub(mw / 2), y);
        y += mh + 1;
    }
    let word = "kdr";
    let shown = if intro { (((t - 0.85) / 0.06).max(0.0) as usize).min(word.len()) } else { word.len() };
    put(buf, cx.saturating_sub(width(word) / 2), y, &word[..shown], bold(th.text), 20);
    y += 1;
    let sub = if app.spaces.is_empty() { "every coding agent, side by side".to_string() } else if app.home { format!("home · {}", pretty(&app.cwd)) } else { format!("workspace {} · {}", app.active_ws + 1, pretty(&app.cwd)) };
    let fade = if intro { ((t - 1.15) / 0.3).clamp(0.0, 1.0) } else { 1.0 };
    put(buf, cx.saturating_sub(width(&sub) / 2), y, &sub, st(mix(th.bg, th.muted, fade)), body.width);
    y += 2;

    // the command line, on a raised surface with an accent edge
    let x0 = cx.saturating_sub(w / 2);
    fill(buf, Rect { x: x0, y, width: w, height: 3 }, th.surface);
    for i in 0..3 { put(buf, x0, y + i, "▌", on(th.accent, th.surface), 1); }
    let cursor = prompt_line(buf, app, th, x0 + 2, y + 1, w.saturating_sub(4), th.surface);
    y += 4;

    // installed agents as clickable chips
    let chips: Vec<crate::agents::Agent> = app.agents.iter().filter(|a| !a.is_shell() && app.is_installed(&a.id)).cloned()
        .chain(std::iter::once(crate::agents::shell(&app.agents))).collect();
    let mut x = x0;
    for a in chips {
        let cw = width(&a.name) + 5;
        if x + cw > x0 + w { x = x0; y += 2; }
        if y + 1 >= body.bottom() { break; }
        let start = x;
        let gx = put(buf, x, y, &format!(" {} ", a.glyph), on(if th.agent_colors { a.color } else { th.text }, th.element).add_modifier(Modifier::BOLD), 3);
        let nx = put(buf, gx, y, &format!("{} ", a.name), on(th.text, th.element), cw);
        hit(app, start, y, nx - start, 1, Hit::Run(a.short().to_string()));
        x = nx + 2;
    }
    y += 2;
    let mut x = x0 + 1;
    for (k, d, what) in [("enter", "pick an agent", Hit::NewTerminal), ("ctrl+q", "commands", Hit::Bar), ("↺", "resume", Hit::Resume), ("?", "help", Hit::Help)] {
        if y >= body.bottom() { break; }
        let start = x;
        x = put(buf, x, y, k, bold(th.muted), 10) + 1;
        x = put(buf, x, y, d, st(th.subtle), 16);
        hit(app, start, y, x - start, 1, what);
        x += 3;
    }
    cursor
}

/// `❯ input` with ghost completion. Returns the cursor cell.
fn prompt_line(buf: &mut Buffer, app: &App, th: &Theme, x0: u16, y: u16, w: u16, bg: Color) -> Option<(u16, u16)> {
    let pulse = if app.cfg.effects { mix(th.muted, th.accent, (app.elapsed() * 2.2).sin() * 0.5 + 0.5) } else { th.accent };
    put(buf, x0, y, "❯", on(if app.input.is_empty() { pulse } else { th.accent }, bg).add_modifier(Modifier::BOLD), 1);
    let room = w.saturating_sub(3);
    let chars: Vec<char> = app.input.chars().collect();
    let start = app.cur.saturating_sub(room.saturating_sub(4) as usize);
    let visible: String = chars[start..].iter().take(room as usize).collect();
    let after = put(buf, x0 + 2, y, &visible, on(th.text, bg), room);
    if app.input.is_empty() {
        put(buf, x0 + 2, y, "cc · cx · agy · new claude · cd ~/folder agy · theme …", on(th.subtle, bg), room);
    } else {
        let (_, list) = app.suggestions();
        if let Some(s) = list.first() {
            let full = match &s.action { Act::Run(l) | Act::Fill(l) => l.trim_end().to_string(), Act::Cd(d) => format!("cd {}", d.display()) };
            let typed = app.input.trim_start();
            if full.to_lowercase().starts_with(&typed.to_lowercase()) && full.len() > typed.len() && app.cur == chars.len() {
                put(buf, after, y, &full[typed.len()..], on(th.subtle, bg), room.saturating_sub(after - x0 - 2));
            }
        }
    }
    Some((x0 + 2 + (app.cur - start) as u16, y))
}

// ---------- status bar ----------

fn draw_status(buf: &mut Buffer, app: &mut App, th: &Theme, r: Rect) {
    let (label, pill) = match app.overlay {
        Overlay::Bar(_) => ("COMMAND", th.warning),
        Overlay::Setup(..) => ("SETUP", th.accent2),
        _ => ("KDR", th.accent),
    };
    let mut x = button(buf, app, r.x + 1, r.y, &format!(" {label} "), Style::default().fg(th.on_accent).bg(pill).add_modifier(Modifier::BOLD), Hit::Bar) + 2;
    let hints: &[(&str, &str)] = match app.overlay {
        Overlay::Bar(_) => &[("tab", "complete"), ("↑↓", "choose"), ("enter", "run"), ("esc", "close")],
        _ if app.showing_home() => &[("enter", "agents"), ("ctrl+q", "commands"), ("ctrl+c", "quit")],
        _ => &[("ctrl+q", "commands"), ("drag title", "move · swap"), ("ctrl+c", "stop · close")],
    };
    let ids: Vec<u64> = app.tabs.iter().map(|t| t.id).collect();
    let (mut working, mut asking) = (0, 0);
    for id in ids {
        if let Some(t) = app.tab_mut(id) {
            match t.status() { Status::Working => working += 1, Status::Waiting => asking += 1, _ => {} }
        }
    }
    let toast = app.toast.as_ref().filter(|(_, at, _)| at.elapsed().as_secs_f32() < 3.5).map(|(t, _, e)| (t.clone(), *e));
    let (text, color) = match toast {
        Some((t, true)) => (format!("✕ {t}"), th.error),
        Some((t, false)) => (format!("✓ {t}"), th.success),
        None => {
            let n = app.tabs.len();
            let mut parts = vec![if n == 0 { "no agents yet".to_string() } else { format!("{n} terminal{}", if n == 1 { "" } else { "s" }) }];
            if working > 0 { parts.push(format!("{working} working")); }
            if asking > 0 { parts.push(format!("{asking} need{} you", if asking == 1 { "s" } else { "" })); }
            (parts.join(" · "), if asking > 0 { th.warning } else { th.subtle })
        }
    };
    let tw = width(&text).min(r.width.saturating_sub(x + 4));
    let rx = r.right().saturating_sub(tw + 1);
    put(buf, rx, r.y, &text, st(color), tw);
    for (k, v) in hints {
        let need = width(k) + width(v) + 4;
        if x + need > rx.saturating_sub(2) { break; }
        x = put(buf, x, r.y, k, st(th.text), 12);
        x = put(buf, x + 1, r.y, v, st(th.subtle), 16) + 3;
    }
}

// ---------- panels ----------

/// A raised surface with a title (tone separates it; no shadow).
fn panel(buf: &mut Buffer, app: &mut App, th: &Theme, r: Rect, title: &str, right: &str) -> Rect {
    fill(buf, r, th.surface);
    if th.surface == Color::Reset {
        Block::bordered().border_type(BorderType::Rounded).border_style(st(th.border)).render(r, buf);
    }
    put(buf, r.x + 2, r.y, &format!(" {title} "), on(th.accent, th.surface).add_modifier(Modifier::BOLD), r.width.saturating_sub(4));
    if !right.is_empty() {
        put(buf, r.right().saturating_sub(width(right) + 3), r.y, &format!(" {right} "), on(th.subtle, th.surface), width(right) + 2);
    }
    hit(app, r.x, r.y, r.width, r.height, Hit::Block);
    Rect { x: r.x + 2, y: r.y + 1, width: r.width.saturating_sub(4), height: r.height.saturating_sub(2) }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let (w, h) = (w.min(area.width.saturating_sub(4)), h.min(area.height.saturating_sub(2)));
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

fn grow_in(app: &App, full: u16) -> u16 {
    if !app.cfg.effects { return full; }
    let k = (app.overlay_at.elapsed().as_secs_f32() / 0.14).min(1.0);
    let k = 1.0 - (1.0 - k).powi(3);
    ((full as f32 * k).ceil() as u16).max(3).min(full)
}

/// Selected-row highlight with an accent bar.
fn row_bg(buf: &mut Buffer, th: &Theme, r: Rect, y: u16) {
    for x in r.x.saturating_sub(1)..r.right() { buf[(x, y)].set_bg(th.element); }
    put(buf, r.x.saturating_sub(2), y, "▌", on(th.accent, th.element), 1);
}

/// The command line (ade/opencode style): suggestions above, input below.
fn draw_bar(buf: &mut Buffer, app: &mut App, th: &Theme, area: Rect, sel: usize) -> Option<(u16, u16)> {
    let (heading, list) = app.suggestions();
    let w = 96.min(area.width.saturating_sub(2));
    let x = area.x + (area.width - w) / 2;
    let iy = area.bottom().saturating_sub(4);
    let max_rows = 10.min(iy.saturating_sub(area.y + 4)) as usize;
    let n = list.len().clamp(1, max_rows.max(1));
    let sel = sel.min(list.len().saturating_sub(1));
    let offset = sel.saturating_sub(n.saturating_sub(1));
    let py = iy.saturating_sub(n as u16 + 2);
    let popup = Rect { x, y: py, width: w, height: n as u16 + 2 };
    fill(buf, popup, th.surface);
    hit(app, popup.x, popup.y, popup.width, popup.height + 3, Hit::Block);
    put(buf, x + 2, py, &format!(" {heading} "), on(th.accent, th.surface).add_modifier(Modifier::BOLD), w);
    if list.is_empty() {
        put(buf, x + 3, py + 1, if heading == "run" { "enter runs it in a terminal" } else { "no match — esc closes" }, on(th.subtle, th.surface), w.saturating_sub(4));
    }
    let inner = Rect { x: x + 3, y: py + 1, width: w.saturating_sub(4), height: n as u16 };
    for (i, s) in list.iter().enumerate().skip(offset).take(n) {
        let y = py + 1 + (i - offset) as u16;
        let chosen = i == sel;
        let bg = if chosen { th.element } else { th.surface };
        if chosen { row_bg(buf, th, inner, y); }
        let mut tx = x + 3;
        if let Some((g, c)) = &s.icon {
            tx = put(buf, tx, y, g, on(if s.disabled { th.subtle } else { *c }, bg).add_modifier(Modifier::BOLD), 2) + 1;
        }
        for (ci, ch) in s.label.chars().enumerate() {
            let is_hit = s.hits.contains(&ci);
            let fg = if s.disabled { th.subtle } else if is_hit { th.accent } else if chosen { th.text } else { th.muted };
            tx = put(buf, tx, y, &ch.to_string(), on(fg, bg).add_modifier(if is_hit || chosen { Modifier::BOLD } else { Modifier::empty() }), 2);
        }
        if s.icon.is_none() && s.hint.starts_with('<') {
            tx = put(buf, tx + 1, y, &s.hint, on(th.subtle, bg), 20);
        }
        let dx = tx.max(x + 24) + 2;
        let hint = if s.hint.starts_with('<') { String::new() } else { s.hint.clone() };
        let hw = width(&hint);
        put(buf, dx, y, &s.detail, on(if chosen { th.muted } else { th.subtle }, bg), (x + w).saturating_sub(dx + hw + 4));
        if !hint.is_empty() { put(buf, (x + w).saturating_sub(3 + hw), y, &hint, on(th.subtle, bg), hw); }
        hit(app, x + 1, y, w.saturating_sub(2), 1, Hit::BarRow(i));
    }
    let input = Rect { x, y: iy, width: w, height: 3 };
    fill(buf, input, th.surface);
    for i in 0..3 { put(buf, x, iy + i, "▌", on(th.accent, th.surface), 1); }
    let keys = "tab complete  ↵ run  esc close";
    put(buf, (x + w).saturating_sub(2 + width(keys)), iy + 1, keys, on(th.subtle, th.surface), width(keys));
    prompt_line(buf, app, th, x + 2, iy + 1, w.saturating_sub(width(keys) + 6), th.surface)
}

fn age(ms: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let s = now.saturating_sub(ms) / 1000;
    match s {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m", s / 60),
        3600..=86_399 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

fn draw_picker(buf: &mut Buffer, app: &mut App, th: &Theme, area: Rect) {
    let items = app.picker_items();
    let (sel, query) = match &app.overlay { Overlay::Picker(p) => (p.sel, p.query.clone()), _ => return };
    let full = (items.len() as u16 + 8).min(area.height.saturating_sub(2));
    let rect = centered(area, 66, grow_in(app, full));
    let inner = panel(buf, app, th, rect, "new terminal", "esc");
    let mut x = put(buf, inner.x, inner.y, "⌕ ", on(th.subtle, th.surface), 2);
    x = put(buf, x, inner.y, if query.is_empty() { "type to search" } else { &query }, on(if query.is_empty() { th.subtle } else { th.text }, th.surface), 24);
    put(buf, x, inner.y, "▏", on(th.accent, th.surface), 1);
    let folder = format!("in {}", short_path(&pretty(&app.cwd), 26));
    button(buf, app, inner.right().saturating_sub(width(&folder)), inner.y, &folder, on(th.muted, th.surface), Hit::PickFolder);
    let rows = inner.height.saturating_sub(5) as usize;
    let first = sel.min(items.len()).saturating_sub(rows.saturating_sub(1));
    let list = Rect { x: inner.x + 1, y: inner.y + 2, width: inner.width.saturating_sub(1), height: rows as u16 };
    for (i, (agent, ok)) in items.iter().enumerate().skip(first).take(rows) {
        let y = list.y + (i - first) as u16;
        let chosen = i == sel;
        let bg = if chosen { th.element } else { th.surface };
        if chosen { row_bg(buf, th, list, y); }
        let num = if i < 9 && query.is_empty() { format!("{}", i + 1) } else { " ".into() };
        let mut x = put(buf, list.x, y, &num, on(th.subtle, bg), 1) + 2;
        x = put(buf, x, y, &agent.glyph, on(if !ok { th.subtle } else if th.agent_colors { agent.color } else { th.text }, bg).add_modifier(Modifier::BOLD), 2) + 1;
        x = put(buf, x, y, &agent.name, on(if !ok { th.subtle } else if chosen { th.text } else { th.muted }, bg).add_modifier(if chosen && *ok { Modifier::BOLD } else { Modifier::empty() }), 20);
        put(buf, x.max(list.x + 26), y, &agent.vendor, on(th.subtle, bg), 14);
        let note = if *ok { agent.short().to_string() } else { "not installed".into() };
        put(buf, list.right().saturating_sub(width(&note) + 1), y, &note, on(th.subtle, bg), 16);
        hit(app, list.x, y, list.width, 1, Hit::PickRow(i));
    }
    let y = list.y + rows.min(items.len().saturating_sub(first)) as u16;
    if y < inner.bottom().saturating_sub(1) {
        let chosen = sel >= items.len();
        if chosen { row_bg(buf, th, list, y); }
        button(buf, app, list.x + 3, y, "+ add your own CLI…", on(th.accent, if chosen { th.element } else { th.surface }), Hit::PickAdd);
    }
    let fy = inner.bottom().saturating_sub(1);
    let (label, c) = if app.cfg.skip { (format!("{BOLT} auto · skips prompts"), BOLT_ON) } else { (format!("{BOLT} ask · prompts on"), th.muted) };
    let x = button(buf, app, inner.x, fy, &label, on(c, th.surface), Hit::ToggleSkip);
    put(buf, x + 3, fy, "↑↓ 1–9 choose · ↵ open · tab folder", on(th.subtle, th.surface), inner.right().saturating_sub(x + 3));
}

fn draw_add(buf: &mut Buffer, app: &mut App, th: &Theme, area: Rect) -> Option<(u16, u16)> {
    let (field, name, command) = match &app.overlay { Overlay::AddCli(f) => (f.field, f.name.clone(), f.command.clone()), _ => return None };
    let rect = centered(area, 64, grow_in(app, 11));
    let inner = panel(buf, app, th, rect, "add your own CLI", "esc");
    put(buf, inner.x, inner.y, "Any command-line agent or tool. It shows up in + terminal,", on(th.muted, th.surface), inner.width);
    put(buf, inner.x, inner.y + 1, "in the sidebar, and as its own word on the command line.", on(th.muted, th.surface), inner.width);
    let mut cursor = None;
    for (i, (label, value, placeholder)) in [("name", &name, "e.g. Qwen Code"), ("command", &command, "e.g. qwen --model qwen3-coder")].iter().enumerate() {
        let y = inner.y + 3 + i as u16 * 2;
        let active = field == i;
        put(buf, inner.x, y, label, on(if active { th.accent } else { th.subtle }, th.surface).add_modifier(Modifier::BOLD), 8);
        let fx = inner.x + 10;
        let fw = inner.width.saturating_sub(10);
        let fbg = if active { th.element } else { th.bg };
        fill(buf, Rect { x: fx, y, width: fw, height: 1 }, fbg);
        let shown = if value.is_empty() { placeholder.to_string() } else { value.to_string() };
        let end = put(buf, fx + 1, y, &shown, on(if value.is_empty() { th.subtle } else { th.text }, fbg), fw.saturating_sub(2));
        hit(app, fx, y, fw, 1, Hit::AddField(i));
        if active { cursor = Some((if value.is_empty() { fx + 1 } else { end }, y)); }
    }
    let y = inner.bottom().saturating_sub(1);
    button(buf, app, inner.right().saturating_sub(10), y, " add  ↵ ", Style::default().fg(th.on_accent).bg(th.accent).add_modifier(Modifier::BOLD), Hit::AddSave);
    put(buf, inner.x, y, "tab switches field", on(th.subtle, th.surface), 24);
    cursor
}

fn draw_resume(buf: &mut Buffer, app: &mut App, th: &Theme, area: Rect, t: f32) {
    let full = 26.min(area.height.saturating_sub(2));
    let rect = centered(area, 104, grow_in(app, full));
    let (wide, loading, filter, sel) = match &app.overlay {
        Overlay::Resume(r) => (r.wide, r.loading, r.filter.clone(), r.sel),
        _ => return,
    };
    let scope = if wide { "all recent folders · tab" } else { "this folder · tab for all" };
    let inner = panel(buf, app, th, rect, "resume a session", scope);
    let mut x = put(buf, inner.x, inner.y, "⌕ ", on(th.subtle, th.surface), 2);
    x = put(buf, x, inner.y, &filter, on(th.text, th.surface), inner.width.saturating_sub(4));
    put(buf, x, inner.y, "▏", on(th.accent, th.surface), 1);
    let list = Rect { x: inner.x + 1, y: inner.y + 2, width: inner.width.saturating_sub(1), height: inner.height.saturating_sub(3) };
    if loading {
        put(buf, list.x, list.y, &format!("{} reading sessions…", art::spinner(t)), on(th.muted, th.surface), list.width);
        return;
    }
    let items: Vec<crate::history::Entry> = app.resume_matches().into_iter().cloned().collect();
    if items.is_empty() {
        put(buf, list.x, list.y, if wide { "No sessions found." } else { "No sessions in this folder · tab shows all recent folders" }, on(th.muted, th.surface), list.width);
        return;
    }
    let rows = list.height as usize;
    let sel = sel.min(items.len() - 1);
    let first = sel.saturating_sub(rows.saturating_sub(1));
    for (i, e) in items.iter().enumerate().skip(first).take(rows) {
        let y = list.y + (i - first) as u16;
        let chosen = i == sel;
        let bg = if chosen { th.element } else { th.surface };
        if chosen { row_bg(buf, th, list, y); }
        let (glyph, alias, c) = crate::agents::by_id(&app.agents, &e.cli).map(|a| (a.glyph.clone(), a.short().to_string(), a.color)).unwrap_or(("·".into(), "?".into(), th.muted));
        let c = if th.agent_colors { c } else { th.text };
        let mut x = put(buf, list.x, y, &glyph, on(c, bg), 2) + 1;
        x = put(buf, x, y, &alias, on(c, bg).add_modifier(Modifier::BOLD), 6);
        x = x.max(list.x + 9);
        let tail = format!("{}  {:>4}", folder_name(std::path::Path::new(&e.cwd)), age(e.updated));
        let room = list.right().saturating_sub(x + width(&tail) + 2);
        put(buf, x, y, &e.title, on(if chosen { th.text } else { th.muted }, bg).add_modifier(if chosen { Modifier::BOLD } else { Modifier::empty() }), room);
        put(buf, list.right().saturating_sub(width(&tail) + 1), y, &tail, on(th.subtle, bg), width(&tail));
        hit(app, list.x, y, list.width, 1, Hit::ResumeRow(i));
    }
}

fn draw_folders(buf: &mut Buffer, app: &mut App, th: &Theme, area: Rect, sel: usize) {
    let items = app.folder_items();
    let rect = centered(area, 72, grow_in(app, items.len() as u16 + 4));
    let inner = panel(buf, app, th, rect, "folders", "new terminals open there");
    let list = Rect { x: inner.x + 1, y: inner.y + 1, width: inner.width.saturating_sub(1), height: inner.height.saturating_sub(1) };
    for (i, d) in items.iter().enumerate() {
        let y = list.y + i as u16;
        if y >= list.bottom() { break; }
        let chosen = i == sel;
        let bg = if chosen { th.element } else { th.surface };
        if chosen { row_bg(buf, th, list, y); }
        let x = put(buf, list.x, y, &format!("{} ", i + 1), on(th.subtle, bg), 3);
        put(buf, x, y, &pretty(std::path::Path::new(d)), on(if chosen { th.text } else { th.muted }, bg), list.width.saturating_sub(4));
        hit(app, list.x, y, list.width, 1, Hit::FolderRow(i));
    }
}

/// First run: choose a theme (live preview), the motion, and a few habits.
fn draw_setup(buf: &mut Buffer, app: &mut App, th: &Theme, area: Rect, step: usize, sel: usize, t: f32) {
    let themes = theme::all();
    let rows = match step { 0 => themes.len() as u16, 1 => 4, _ => 4 };
    let rect = centered(area, 72, rows + 9);
    let inner = panel(buf, app, th, rect, "welcome to kdr", &format!("{}/3", step + 1));
    let mut x = inner.x;
    for (i, name) in ["look", "motion", "habits"].iter().enumerate() {
        let c = if i == step { th.accent } else if i < step { th.success } else { th.subtle };
        x = put(buf, x, inner.y, if i < step { "✓ " } else if i == step { "● " } else { "○ " }, on(c, th.surface), 2);
        x = put(buf, x, inner.y, name, on(if i == step { th.text } else { th.subtle }, th.surface).add_modifier(if i == step { Modifier::BOLD } else { Modifier::empty() }), 8) + 3;
    }
    let question = match step {
        0 => "How should it look?  (moving through the list previews it)",
        1 => "Animated, or perfectly calm?",
        _ => "A few habits — enter toggles:",
    };
    put(buf, inner.x, inner.y + 2, question, on(th.text, th.surface).add_modifier(Modifier::BOLD), inner.width);
    let list = Rect { x: inner.x + 2, y: inner.y + 4, width: inner.width.saturating_sub(2), height: rows };
    match step {
        0 => {
            for (i, tm) in themes.iter().enumerate() {
                let y = list.y + i as u16;
                let chosen = i == sel;
                let bg = if chosen { th.element } else { th.surface };
                if chosen { row_bg(buf, th, list, y); }
                let mut x = list.x;
                for c in [tm.accent, tm.working, tm.success, tm.warning, tm.error] { x = put(buf, x, y, "●", on(c, bg), 1); }
                x += 2;
                x = put(buf, x, y, tm.label, on(if chosen { th.text } else { th.muted }, bg).add_modifier(if chosen { Modifier::BOLD } else { Modifier::empty() }), 14);
                let bx = x.max(list.x + 22);
                put(buf, bx, y, tm.blurb, on(th.subtle, bg), list.right().saturating_sub(bx));
                hit(app, list.x, y, list.width, 1, Hit::SetupRow(i));
            }
        }
        1 => {
            for (i, (label, blurb)) in App::SETUP_EFFECTS.iter().enumerate() {
                let y = list.y + i as u16 * 2;
                let chosen = i == sel;
                let bg = if chosen { th.element } else { th.surface };
                if chosen { row_bg(buf, th, list, y); row_bg(buf, th, list, y + 1); }
                let icon = if i == 0 { art::spinner(t) } else { "─" };
                let x = put(buf, list.x, y, icon, on(th.accent, bg), 2) + 1;
                put(buf, x, y, label, on(th.text, bg).add_modifier(Modifier::BOLD), 20);
                put(buf, x, y + 1, blurb, on(th.subtle, bg), list.width.saturating_sub(4));
                hit(app, list.x, y, list.width, 2, Hit::SetupRow(i));
            }
        }
        _ => {
            for (i, (label, on_)) in app.setup_options().iter().enumerate() {
                let y = list.y + i as u16;
                let chosen = i == sel;
                let bg = if chosen { th.element } else { th.surface };
                if chosen { row_bg(buf, th, list, y); }
                if i < 3 {
                    let x = put(buf, list.x, y, if *on_ { "◉" } else { "○" }, on(if *on_ { th.success } else { th.subtle }, bg), 1) + 2;
                    put(buf, x, y, label, on(if chosen { th.text } else { th.muted }, bg), list.width);
                } else {
                    put(buf, list.x + 3, y, label, on(th.accent, bg).add_modifier(Modifier::BOLD), list.width);
                }
                hit(app, list.x, y, list.width, 1, Hit::SetupRow(i));
            }
        }
    }
    put(buf, inner.x, inner.bottom().saturating_sub(1), "↑↓ choose · enter next · esc back · later: ctrl+q → setup", on(th.subtle, th.surface), inner.width);
}

fn draw_help(buf: &mut Buffer, app: &mut App, th: &Theme, area: Rect) {
    let lines: &[(&str, &str)] = &[
        ("+ terminal  ·  enter", "choose an agent; it opens next to the others"),
        ("+ (top)  ·  alt+t", "new workspace with its own terminals"),
        ("ctrl+q", "command line: new claude · right codex · swap 2 · theme nord …"),
        ("cc cx agy oc cmd sh", "quick words; also cd ~/x agy · cx --model … · npm run dev"),
        ("add <name> <command>", "your own CLI (or + add your own CLI in the sidebar)"),
        ("", ""),
        ("drag a title", "onto another terminal: edge splits, centre swaps"),
        ("", "onto a workspace (top or sidebar) moves it there"),
        ("⇅ ⇄ · ⤢ · ×", "turn a pair · full size · close   ·   drag gaps to resize"),
        ("● blue / orange / green", "working · asking you something (alt+a jumps there) · idle"),
        ("", ""),
        ("alt+arrows  alt+[ ]", "move between terminals   ·   alt+1…9 workspaces"),
        ("alt+h  ·  ⌂ home", "the home workspace: start screen and input, always there"),
        ("ϟ auto / ask (top)", "click: new agents skip permission prompts (yellow) or ask (grey)"),
        ("", "a yellow ϟ in a title: that agent runs without asking"),
        ("quit · reopen", "kdr reopens your workspaces and conversations · kdr --fresh starts empty"),
        ("ctrl+c", "stops an agent · at an empty prompt closes the terminal"),
        ("", "on the start screen leaves kdr   ·   shift+drag selects text"),
    ];
    let rect = centered(area, 98, lines.len() as u16 + 3);
    let inner = panel(buf, app, th, rect, "kdr", "click or any key closes");
    hit(app, rect.x, rect.y, rect.width, rect.height, Hit::Dismiss);
    for (i, (k, d)) in lines.iter().enumerate() {
        let y = inner.y + i as u16;
        if y >= inner.bottom() { break; }
        put(buf, inner.x, y, k, on(th.text, th.surface).add_modifier(Modifier::BOLD), 28);
        put(buf, inner.x + 29, y, d, on(th.muted, th.surface), inner.width.saturating_sub(29));
    }
}

fn draw_drag(buf: &mut Buffer, app: &App, th: &Theme) {
    let Some(Drag::Tab { id, at, moved: true, .. }) = &app.drag else { return };
    let over_ws = app.hits.iter().rev().find(|(r, _)| inside(*r, at.0, at.1)).is_some_and(|(_, h)| matches!(h, Hit::Session(_)));
    if !over_ws {
        if let Some((target, side, zone)) = app.drop_target(*id, at.0, at.1) {
            let zone = zone.intersection(buf.area);
            for y in zone.y..zone.bottom() {
                for x in zone.x..zone.right() {
                    let c = &mut buf[(x, y)];
                    c.bg = mix(if c.bg == Color::Reset { th.panel } else { c.bg }, th.accent2, 0.3);
                }
            }
            let name = app.tab(target).map(|t| t.agent.name.clone()).unwrap_or_default();
            let label = match side {
                Side::Center => format!(" ⇄  swap with {name} "),
                Side::Left => " ←  place left ".into(),
                Side::Right => " →  place right ".into(),
                Side::Top => " ↑  place above ".into(),
                Side::Bottom => " ↓  place below ".into(),
            };
            let lw = width(&label);
            put(buf, zone.x + zone.width.saturating_sub(lw) / 2, zone.y + zone.height / 2, &label, Style::default().fg(th.on_accent).bg(th.accent2).add_modifier(Modifier::BOLD), lw);
        }
    }
    if let Some(tab) = app.tab(*id) {
        let ghost = format!(" {} {}{} ", tab.agent.glyph, tab.agent.name, if over_ws { " → workspace" } else { "" });
        let x = (at.0 + 2).min(buf.area.right().saturating_sub(width(&ghost)));
        put(buf, x, at.1, &ghost, Style::default().fg(th.on_accent).bg(th.accent).add_modifier(Modifier::BOLD), width(&ghost));
    }
}
