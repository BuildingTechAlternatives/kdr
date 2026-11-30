//! Colour themes: semantic tokens every view reads from (never hard-coded colours).
//! The kdr family is ours; tokyonight, catppuccin, rosepine, gruvbox and nord follow
//! the palettes in ade's theme set (MIT).

use ratatui::style::Color;

#[derive(Clone)]
pub struct Theme {
    pub name: &'static str,
    pub label: &'static str,
    pub blurb: &'static str,
    /// app background (Reset = the host terminal's own background)
    pub bg: Color,
    /// background inside terminal panes
    pub panel: Color,
    /// raised surfaces: dialogs, popups
    pub surface: Color,
    /// interactive elements on surfaces: chips, selected rows, hover
    pub element: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub subtle: Color,
    pub accent: Color,
    pub accent2: Color,
    /// status: an agent at work (blue)
    pub working: Color,
    pub success: Color,
    /// status: an agent asking you something (orange)
    pub warning: Color,
    pub error: Color,
    /// text on top of `accent`
    pub on_accent: Color,
    /// 16-colour ANSI palette for the agents' output (None = the host terminal's)
    pub ansi: Option<[Color; 16]>,
    /// agents' own brand colours on their icons
    pub agent_colors: bool,
}

const fn rgb(h: u32) -> Color {
    Color::Rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

macro_rules! ansi {
    ($($c:expr),*) => { Some([$(rgb($c)),*]) };
}

pub fn all() -> Vec<Theme> {
    // the kdr family: graphite, colour only where it means something (status, agents)
    let fam = |name: &'static str, label: &'static str, blurb: &'static str, accent: u32, accent2: u32, on: u32| Theme {
        name, label, blurb,
        bg: rgb(0x0f1012), panel: rgb(0x0b0c0d), surface: rgb(0x17181b), element: rgb(0x222429), border: rgb(0x2b2e34),
        text: rgb(0xe9ebee), muted: rgb(0x9ba1a9), subtle: rgb(0x5c6169),
        accent: rgb(accent), accent2: rgb(accent2), working: rgb(0x60a5fa), success: rgb(0x4ade80), warning: rgb(0xfb923c), error: rgb(0xf87171),
        on_accent: rgb(on),
        ansi: ansi!(0x222429, 0xf87171, 0x4ade80, 0xfacc15, 0x60a5fa, 0xc084fc, 0x22d3ee, 0xd4d7dc,
                    0x5c6169, 0xfca5a5, 0x86efac, 0xfde68a, 0x93c5fd, 0xd8b4fe, 0x67e8f9, 0xf5f6f8),
        agent_colors: true,
    };
    vec![
        fam("kdr", "kdr", "clean · graphite and white, colour only for status", 0xe9ebee, 0x9ba1a9, 0x0f1012),
        fam("frost", "kdr frost", "clean · graphite with a sky-blue edge", 0x7dd3fc, 0x60a5fa, 0x0b1a24),
        fam("sage", "kdr sage", "clean · graphite with a soft green edge", 0x86efac, 0x4ade80, 0x0c1a10),
        fam("ember", "kdr ember", "clean · graphite with a warm amber edge", 0xfcd34d, 0xfbbf24, 0x1c1404),
        Theme {
            name: "mono", label: "kdr mono", blurb: "the calmest · no colour at all",
            bg: rgb(0x111111), panel: rgb(0x0c0c0c), surface: rgb(0x1a1a1a), element: rgb(0x262626), border: rgb(0x333333),
            text: rgb(0xe8e8e8), muted: rgb(0x9e9e9e), subtle: rgb(0x5e5e5e),
            accent: rgb(0xe8e8e8), accent2: rgb(0xb5b5b5), working: rgb(0xb5b5b5), success: rgb(0xb5b5b5), warning: rgb(0xe8915a), error: rgb(0xe8e8e8),
            on_accent: rgb(0x111111),
            ansi: None,
            agent_colors: false,
        },
        Theme {
            name: "tokyonight", label: "Tokyo Night", blurb: "colourful · deep blue night",
            bg: rgb(0x16161e), panel: rgb(0x1a1b26), surface: rgb(0x1f2335), element: rgb(0x292e42), border: rgb(0x292e42),
            text: rgb(0xc0caf5), muted: rgb(0x7982a9), subtle: rgb(0x414868),
            accent: rgb(0x7aa2f7), accent2: rgb(0xbb9af7), working: rgb(0x7dcfff), success: rgb(0x9ece6a), warning: rgb(0xff9e64), error: rgb(0xf7768e),
            on_accent: rgb(0x16161e),
            ansi: ansi!(0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
                        0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5),
            agent_colors: true,
        },
        Theme {
            name: "catppuccin", label: "Catppuccin", blurb: "colourful · soft pastels",
            bg: rgb(0x11111b), panel: rgb(0x1e1e2e), surface: rgb(0x181825), element: rgb(0x313244), border: rgb(0x313244),
            text: rgb(0xcdd6f4), muted: rgb(0xa6adc8), subtle: rgb(0x585b70),
            accent: rgb(0xcba6f7), accent2: rgb(0x89b4fa), working: rgb(0x89dceb), success: rgb(0xa6e3a1), warning: rgb(0xfab387), error: rgb(0xf38ba8),
            on_accent: rgb(0x11111b),
            ansi: ansi!(0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
                        0x585b70, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8),
            agent_colors: true,
        },
        Theme {
            name: "rosepine", label: "Rosé Pine", blurb: "colourful · muted rose",
            bg: rgb(0x131120), panel: rgb(0x191724), surface: rgb(0x1f1d2e), element: rgb(0x26233a), border: rgb(0x26233a),
            text: rgb(0xe0def4), muted: rgb(0x908caa), subtle: rgb(0x524f67),
            accent: rgb(0xc4a7e7), accent2: rgb(0xebbcba), working: rgb(0x9ccfd8), success: rgb(0x9ccfd8), warning: rgb(0xf6a26b), error: rgb(0xeb6f92),
            on_accent: rgb(0x191724),
            ansi: ansi!(0x26233a, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
                        0x6e6a86, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4),
            agent_colors: true,
        },
        Theme {
            name: "gruvbox", label: "Gruvbox", blurb: "colourful · warm retro",
            bg: rgb(0x1d2021), panel: rgb(0x282828), surface: rgb(0x32302f), element: rgb(0x3c3836), border: rgb(0x3c3836),
            text: rgb(0xebdbb2), muted: rgb(0xa89984), subtle: rgb(0x665c54),
            accent: rgb(0xfe8019), accent2: rgb(0x83a598), working: rgb(0x83a598), success: rgb(0xb8bb26), warning: rgb(0xfe8019), error: rgb(0xfb4934),
            on_accent: rgb(0x1d2021),
            ansi: ansi!(0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
                        0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2),
            agent_colors: true,
        },
        Theme {
            name: "nord", label: "Nord", blurb: "colourful · arctic blue",
            bg: rgb(0x242933), panel: rgb(0x2e3440), surface: rgb(0x3b4252), element: rgb(0x434c5e), border: rgb(0x3b4252),
            text: rgb(0xeceff4), muted: rgb(0xa5adbd), subtle: rgb(0x4c566a),
            accent: rgb(0x88c0d0), accent2: rgb(0xb48ead), working: rgb(0x88c0d0), success: rgb(0xa3be8c), warning: rgb(0xd08770), error: rgb(0xbf616a),
            on_accent: rgb(0x242933),
            ansi: ansi!(0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
                        0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4),
            agent_colors: true,
        },
        Theme {
            name: "system", label: "System", blurb: "your terminal's own colours and transparency",
            bg: Color::Reset, panel: Color::Reset, surface: Color::Reset, element: Color::Indexed(8), border: Color::Indexed(8),
            text: Color::Reset, muted: Color::Indexed(7), subtle: Color::Indexed(8),
            accent: Color::Indexed(5), accent2: Color::Indexed(6), working: Color::Indexed(4), success: Color::Indexed(2), warning: Color::Indexed(208), error: Color::Indexed(1),
            on_accent: Color::Indexed(0),
            ansi: None,
            agent_colors: true,
        },
    ]
}

pub fn find(name: &str) -> Theme {
    let list = all();
    let n = name.to_ascii_lowercase();
    let n = n.trim_start_matches("kdr ").trim_start_matches("kdr-");
    list.iter().find(|t| t.name == n || t.label.eq_ignore_ascii_case(name)).cloned().unwrap_or_else(|| list[0].clone())
}

/// RGB of an xterm-256 colour (16..255).
pub fn xterm256(n: u8) -> Color {
    if n < 232 {
        let i = n - 16;
        let v = |k: u8| if k == 0 { 0 } else { 55 + k * 40 };
        Color::Rgb(v(i / 36), v((i / 6) % 6), v(i % 6))
    } else {
        let g = 8 + (n - 232) * 10;
        Color::Rgb(g, g, g)
    }
}

/// Blend two RGB colours; non-RGB colours are returned unchanged (`a`).
pub fn mix(a: Color, b: Color, k: f32) -> Color {
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let k = k.clamp(0.0, 1.0);
            let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
            Color::Rgb(l(r1, r2), l(g1, g2), l(b1, b2))
        }
        _ => if k >= 0.5 { b } else { a },
    }
}

pub fn parse_hex(s: &str) -> Option<Color> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 { return None; }
    u32::from_str_radix(h, 16).ok().map(rgb)
}
