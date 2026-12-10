//! Themes (ADR-0013, ADR-0014): the UI names its colours by the 8 ANSI
//! colours (cyan = accent, yellow = mentions, red = errors, …); a theme maps
//! those slots to other colours. No theme means the terminal's own palette.

use std::collections::HashMap;
use std::sync::OnceLock;

use ratatui::style::Color;
use serde::Deserialize;

static THEME: OnceLock<HashMap<Color, Color>> = OnceLock::new();

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    colors: HashMap<String, String>,
}

const SLOTS: [(&str, Color); 8] = [
    ("black", Color::Black),
    ("red", Color::Red),
    ("green", Color::Green),
    ("yellow", Color::Yellow),
    ("blue", Color::Blue),
    ("magenta", Color::Magenta),
    ("cyan", Color::Cyan),
    ("white", Color::Gray),
];

const LIGHT: &str = r##"[colors]
# Darker shades that stay readable on a light background (256-colour indexes).
yellow = "136"
cyan = "30"
green = "28"
magenta = "127"
blue = "25"
"##;

const HIGH_CONTRAST: &str = r##"[colors]
red = "lightred"
green = "lightgreen"
yellow = "lightyellow"
blue = "lightblue"
magenta = "lightmagenta"
cyan = "lightcyan"
"##;

/// Parses a theme: `[colors]` with slot = colour (`#rrggbb`, a name, or a 0-255 index).
pub fn parse(text: &str) -> Result<HashMap<Color, Color>, String> {
    let file: ThemeFile = toml_parse(text)?;
    let mut map = HashMap::new();
    for (slot, value) in file.colors {
        let from = SLOTS
            .iter()
            .find(|(n, _)| *n == slot)
            .map(|(_, c)| *c)
            .ok_or_else(|| {
                format!(
                    "unknown colour slot `{slot}`; use {}",
                    SLOTS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
                )
            })?;
        let to: Color = value
            .parse()
            .map_err(|_| format!("`{value}` is not a colour (#rrggbb, a name or 0-255)"))?;
        map.insert(from, to);
    }
    Ok(map)
}

fn toml_parse(text: &str) -> Result<ThemeFile, String> {
    outpost_core::config::from_toml(text)
}

/// Loads the named theme once at start.
pub fn init(name: Option<&str>) -> Result<(), String> {
    let map = match name.unwrap_or("default") {
        "default" => HashMap::new(),
        "light" => parse(LIGHT)?,
        "high-contrast" => parse(HIGH_CONTRAST)?,
        other => {
            let path = outpost_core::paths::config_dir()
                .join("themes")
                .join(format!("{other}.toml"));
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("theme `{other}` ({}): {e}", path.display()))?;
            parse(&text).map_err(|e| format!("{}: {e}", path.display()))?
        }
    };
    let _ = THEME.set(map);
    Ok(())
}

/// The colour a slot shows as.
pub fn map(c: Color) -> Color {
    THEME.get().and_then(|m| m.get(&c)).copied().unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_themes_parse_and_errors_name_the_problem() {
        assert_eq!(parse(LIGHT).unwrap()[&Color::Yellow], Color::Indexed(136));
        assert_eq!(
            parse(HIGH_CONTRAST).unwrap()[&Color::Cyan],
            Color::LightCyan
        );
        assert_eq!(
            parse("[colors]\ncyan = \"#7aa2f7\"").unwrap()[&Color::Cyan],
            Color::Rgb(0x7a, 0xa2, 0xf7)
        );
        assert!(
            parse("[colors]\nteal = \"red\"")
                .unwrap_err()
                .contains("unknown colour slot")
        );
        assert!(
            parse("[colors]\ncyan = \"nope\"")
                .unwrap_err()
                .contains("not a colour")
        );
    }
}
