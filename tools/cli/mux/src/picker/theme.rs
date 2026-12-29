use ratatui::style::Color;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
pub struct Theme {
    // Recorded when a palette loads. The picker title no longer shows it.
    #[allow(dead_code)]
    pub name: &'static str,
    pub background: Color,
    pub surface: Color,
    pub highlight: Color,
    pub foreground: Color,
    pub muted: Color,
    pub primary: Color,
    pub secondary: Color,
    pub accent: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
}

impl Theme {
    pub fn load() -> Self {
        if let Ok(name) = std::env::var("MUX_THEME") {
            if let Some(theme) = named(&name) {
                return theme;
            }
        }
        if let Some(name) = selected_theme_name() {
            if let Some(theme) = named(&name) {
                return theme;
            }
            if let Some(theme) = load_palette(&name) {
                return theme;
            }
        }
        electric_neon()
    }
}

fn selected_theme_name() -> Option<String> {
    if let Ok(name) = std::env::var("DOTFILES_THEME") {
        if !name.trim().is_empty() {
            return Some(name);
        }
    }
    for path in theme_name_paths() {
        if let Ok(name) = fs::read_to_string(path) {
            let name = name.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn theme_name_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = dirs::home_dir() {
        paths.push(home.join(".dotfiles/themes/current/name"));
        paths.push(home.join(".config/mux-session-manager/theme"));
    }
    paths.push(PathBuf::from("themes/current/name"));
    paths
}

fn load_palette(name: &str) -> Option<Theme> {
    let mut candidates = Vec::new();
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(format!(".dotfiles/themes/{name}/palette.lua")));
    }
    candidates.push(PathBuf::from(format!("themes/{name}/palette.lua")));
    for path in candidates {
        if let Ok(contents) = fs::read_to_string(path) {
            return parse_palette(name, &contents);
        }
    }
    None
}

fn parse_palette(name: &str, contents: &str) -> Option<Theme> {
    let color = |key: &str| extract_hex(contents, key);
    Some(Theme {
        name: leak_name(name),
        background: color("background")?,
        surface: color("surface").or_else(|| color("background"))?,
        highlight: color("surface_highlight")
            .or_else(|| color("surface"))
            .or_else(|| color("background"))?,
        foreground: color("foreground")?,
        muted: color("muted").unwrap_or(Color::DarkGray),
        primary: color("primary")?,
        secondary: color("secondary").or_else(|| color("primary"))?,
        accent: color("accent")
            .or_else(|| color("secondary"))
            .or_else(|| color("primary"))?,
        success: color("success").unwrap_or(Color::Green),
        warning: color("warning").unwrap_or(Color::Yellow),
        error: color("error").unwrap_or(Color::Red),
    })
}

fn extract_hex(contents: &str, key: &str) -> Option<Color> {
    let needle = format!("{key} = '#");
    let start = contents.find(&needle)? + needle.len();
    let hex = contents.get(start..start + 6)?;
    parse_hex(hex)
}

fn parse_hex(hex: &str) -> Option<Color> {
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(Color::Rgb(
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    ))
}

fn leak_name(name: &str) -> &'static str {
    match name {
        "electric-neon" => "electric-neon",
        "place-in-space" => "place-in-space",
        "the-matrix" => "the-matrix",
        "spong-bob" => "spong-bob",
        "tokyo-night" => "tokyo-night",
        "rose-pine" => "rose-pine",
        "catppuccin" => "catppuccin",
        _ => "custom",
    }
}

fn named(name: &str) -> Option<Theme> {
    Some(match name {
        "electric-neon" => electric_neon(),
        "place-in-space" => place_in_space(),
        "the-matrix" => the_matrix(),
        "spong-bob" => spong_bob(),
        "tokyo-night" | "tokyonight" => tokyo_night(),
        "rose-pine" | "rosepine" => rose_pine(),
        "catppuccin" | "catppuccin-mocha" => catppuccin(),
        _ => return None,
    })
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

pub fn electric_neon() -> Theme {
    Theme {
        name: "electric-neon",
        background: rgb(0x1b0b23),
        surface: rgb(0x302136),
        highlight: rgb(0x32344d),
        foreground: rgb(0xf0e6f6),
        muted: rgb(0x7a667f),
        primary: rgb(0x33ccff),
        secondary: rgb(0xff3399),
        accent: rgb(0x9c27b0),
        success: rgb(0x00ff88),
        warning: rgb(0xffff00),
        error: rgb(0xff3366),
    }
}

fn place_in_space() -> Theme {
    Theme {
        name: "place-in-space",
        background: rgb(0x101426),
        surface: rgb(0x252a48),
        highlight: rgb(0x384568),
        foreground: rgb(0xf4f2ff),
        muted: rgb(0x8595b5),
        primary: rgb(0x57d7e0),
        secondary: rgb(0xde88ba),
        accent: rgb(0xa94fa5),
        success: rgb(0x63d8d2),
        warning: rgb(0xf0b76e),
        error: rgb(0xe3295e),
    }
}

fn the_matrix() -> Theme {
    Theme {
        name: "the-matrix",
        background: rgb(0x0a1a0a),
        surface: rgb(0x0d2b0d),
        highlight: rgb(0x142814),
        foreground: rgb(0xb3ffb3),
        muted: rgb(0x3d6b3d),
        primary: rgb(0x00ff41),
        secondary: rgb(0x00cc33),
        accent: rgb(0x00cc99),
        success: rgb(0x00ff41),
        warning: rgb(0xccff00),
        error: rgb(0xff3333),
    }
}

fn spong_bob() -> Theme {
    Theme {
        name: "spong-bob",
        background: rgb(0x083b4c),
        surface: rgb(0x0d4d60),
        highlight: rgb(0x17657a),
        foreground: rgb(0xfff8c7),
        muted: rgb(0x82aeb8),
        primary: rgb(0xf7e948),
        secondary: rgb(0x52d6e8),
        accent: rgb(0xff7bac),
        success: rgb(0x86d64b),
        warning: rgb(0xf5a623),
        error: rgb(0xe94b3c),
    }
}

fn tokyo_night() -> Theme {
    Theme {
        name: "tokyo-night",
        background: rgb(0x1a1b26),
        surface: rgb(0x24283b),
        highlight: rgb(0x414868),
        foreground: rgb(0xc0caf5),
        muted: rgb(0x565f89),
        primary: rgb(0x7aa2f7),
        secondary: rgb(0xbb9af7),
        accent: rgb(0x7dcfff),
        success: rgb(0x9ece6a),
        warning: rgb(0xe0af68),
        error: rgb(0xf7768e),
    }
}

fn rose_pine() -> Theme {
    Theme {
        name: "rose-pine",
        background: rgb(0x191724),
        surface: rgb(0x1f1d2e),
        highlight: rgb(0x26233a),
        foreground: rgb(0xe0def4),
        muted: rgb(0x6e6a86),
        primary: rgb(0xc4a7e7),
        secondary: rgb(0xebbcba),
        accent: rgb(0x9ccfd8),
        success: rgb(0x31748f),
        warning: rgb(0xf6c177),
        error: rgb(0xeb6f92),
    }
}

fn catppuccin() -> Theme {
    Theme {
        name: "catppuccin",
        background: rgb(0x1e1e2e),
        surface: rgb(0x313244),
        highlight: rgb(0x45475a),
        foreground: rgb(0xcdd6f4),
        muted: rgb(0x6c7086),
        primary: rgb(0x89b4fa),
        secondary: rgb(0xf5c2e7),
        accent: rgb(0xcba6f7),
        success: rgb(0xa6e3a1),
        warning: rgb(0xf9e2af),
        error: rgb(0xf38ba8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_palette_lua_colors() {
        let theme = parse_palette(
            "electric-neon",
            "background = '#1b0b23'\nforeground = '#f0e6f6'\nprimary = '#33ccff'\nsurface = '#302136'\nsurface_highlight = '#32344d'\nmuted = '#7a667f'\n",
        )
        .unwrap();
        assert_eq!(theme.primary, Color::Rgb(0x33, 0xcc, 0xff));
    }

    #[test]
    fn named_theme_lookup() {
        assert_eq!(named("tokyo-night").unwrap().name, "tokyo-night");
        assert!(named("missing").is_none());
    }
}
