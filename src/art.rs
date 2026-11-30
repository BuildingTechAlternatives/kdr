//! The BTA ink mark, drawn with half-block "pixels" (each terminal cell is two
//! square-ish pixels, top and bottom), so it stays crisp and can move: a drop
//! falls, splashes into a ripple, and three slabs settle into a stack.

use ratatui::buffer::Buffer;
use ratatui::style::Color;


pub struct Canvas {
    pub w: usize,
    pub h: usize,
    px: Vec<Option<Color>>,
}

impl Canvas {
    pub fn new(cols: u16, rows: u16) -> Self {
        let (w, h) = (cols as usize, rows as usize * 2);
        Canvas { w, h, px: vec![None; w * h] }
    }

    fn set(&mut self, x: i32, y: i32, c: Color) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            self.px[y as usize * self.w + x as usize] = Some(c);
        }
    }

    /// Filled isometric slab: |x-cx|/hw + |y-cy|/hh <= 1 (pixel centres).
    pub fn rhombus(&mut self, cx: f32, cy: f32, hw: f32, hh: f32, c: Color) {
        if hw < 0.5 || hh < 0.5 {
            return;
        }
        for y in (cy - hh).floor() as i32..=(cy + hh).ceil() as i32 {
            for x in (cx - hw).floor() as i32..=(cx + hw).ceil() as i32 {
                let d = ((x as f32 + 0.5) - cx).abs() / hw + ((y as f32 + 0.5) - cy).abs() / hh;
                if d <= 1.0 {
                    self.set(x, y, c);
                }
            }
        }
    }

    pub fn disc(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: Color) {
        if rx <= 0.2 || ry <= 0.2 {
            return;
        }
        for y in (cy - ry).floor() as i32..=(cy + ry).ceil() as i32 {
            for x in (cx - rx).floor() as i32..=(cx + rx).ceil() as i32 {
                let (dx, dy) = (((x as f32 + 0.5) - cx) / rx, ((y as f32 + 0.5) - cy) / ry);
                if dx * dx + dy * dy <= 1.0 {
                    self.set(x, y, c);
                }
            }
        }
    }

    /// Thin elliptical ring (a ripple on the page).
    pub fn ring(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: Color) {
        if rx < 1.0 {
            return;
        }
        let steps = (rx * 8.0) as i32 + 16;
        for i in 0..steps {
            let a = i as f32 / steps as f32 * std::f32::consts::TAU;
            self.set((cx + a.cos() * rx).floor() as i32, (cy + a.sin() * ry).floor() as i32, c);
        }
    }

    /// Paint into the buffer: one cell = top pixel (fg of ▀) + bottom pixel (bg).
    pub fn render(&self, buf: &mut Buffer, x0: u16, y0: u16) {
        let area = buf.area;
        for row in 0..self.h / 2 {
            for col in 0..self.w {
                let (x, y) = (x0 + col as u16, y0 + row as u16);
                if x >= area.right() || y >= area.bottom() {
                    continue;
                }
                let top = self.px[(row * 2) * self.w + col];
                let bot = self.px[(row * 2 + 1) * self.w + col];
                let cell = &mut buf[(x, y)];
                match (top, bot) {
                    (None, None) => {}
                    (Some(t), None) => { cell.set_symbol("▀").set_fg(t).set_bg(Color::Reset); }
                    (None, Some(b)) => { cell.set_symbol("▄").set_fg(b).set_bg(Color::Reset); }
                    (Some(t), Some(b)) if t == b => { cell.set_symbol("█").set_fg(t).set_bg(Color::Reset); }
                    (Some(t), Some(b)) => { cell.set_symbol("▀").set_fg(t).set_bg(b); }
                }
            }
        }
    }
}

fn clamp01(t: f32) -> f32 { t.clamp(0.0, 1.0) }
fn span(t: f32, a: f32, b: f32) -> f32 { clamp01((t - a) / (b - a)) }
fn ease_in(t: f32) -> f32 { t * t * t }
fn ease_out(t: f32) -> f32 { 1.0 - (1.0 - t).powi(3) }
fn back(t: f32) -> f32 { 1.0 + 2.2 * (t - 1.0).powi(3) + 1.2 * (t - 1.0).powi(2) }

/// Size of the mark in cells for a given scale.
pub fn mark_size(scale: f32) -> (u16, u16) {
    let hw = 12.0 * scale;
    let hh = 6.0 * scale;
    let gap = 5.6 * scale;
    let head = 8.0 * scale;
    ((hw * 2.0 + 4.0).ceil() as u16, ((head + hh * 2.0 + gap * 2.0 + 3.0) / 2.0).ceil() as u16)
}

/// The mark at `t` seconds. `intro` plays the full fall-splash-settle sequence;
/// otherwise the stack rests and a drop falls onto it every few seconds.
pub fn mark(scale: f32, t: f32, intro: bool, tones: [Color; 3]) -> Canvas {
    let (cols, rows) = mark_size(scale);
    let mut c = Canvas::new(cols, rows);
    let hw = 12.0 * scale;
    let hh = 6.0 * scale;
    let gap = 5.6 * scale;
    let head = 8.0 * scale;
    let cx = c.w as f32 / 2.0;
    let top = head + hh + 0.5;

    // drop timing: the intro starts with it; at rest it repeats every 5.5 s
    fn settling(t: f32, i: usize) -> f32 { back(span(t, 0.38 + i as f32 * 0.09, 0.95 + i as f32 * 0.09)) }
    fn resting(_t: f32, _i: usize) -> f32 { 1.0 }
    let (fall_t, settle): (f32, fn(f32, usize) -> f32) = if intro { (t, settling) } else { (t % 5.5, resting) };

    for i in (0..3).rev() {
        let k = settle(t, i).max(0.0);
        if k <= 0.01 {
            continue;
        }
        let y = top + gap * i as f32 * ease_out(clamp01(k));
        c.rhombus(cx, y, hw * k.min(1.15), hh * k.min(1.15), tones[i]);
    }

    let fall = span(fall_t, 0.0, 0.42);
    if fall < 1.0 && (intro || fall_t < 0.42) {
        let y = -2.0 + (top - 1.0 + 2.0) * ease_in(fall);
        let stretch = 1.0 + ease_in(fall) * 0.8;
        c.disc(cx, y, 1.6 * scale.max(0.7) / stretch.sqrt(), 1.6 * scale.max(0.7) * stretch, tones[0]);
    }
    // ripples spread over the top slab after impact
    for (n, delay) in [(0usize, 0.0f32), (1, 0.14)] {
        let r = span(fall_t, 0.42 + delay, 1.25 + delay);
        if r > 0.0 && r < 1.0 {
            let rx = 2.0 + hw * 1.25 * ease_out(r);
            let color = if r < 0.5 { tones[1] } else { tones[2] };
            let _ = n;
            c.ring(cx, top, rx, rx / 2.0, color);
        }
    }
    c
}

/// Braille spinner for agents at work.
pub fn spinner(t: f32) -> &'static str {
    const F: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    F[((t * 12.0) as usize) % F.len()]
}
