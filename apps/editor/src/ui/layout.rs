//! Persisted editor layout and UI preferences stored in the OS user config directory.
//!
//! Never writes into the installation directory or into the opened game project.
//! Uses a minimal dependency-free JSON reader/writer so `apps/editor` requires
//! zero extra Cargo dependencies.

use std::path::{Path, PathBuf};

pub const LAYOUT_FILE_NAME: &str = "editor-layout.json";
pub const DEFAULT_LEFT_WIDTH: f32 = 220.0;
pub const DEFAULT_RIGHT_WIDTH: f32 = 308.0;
pub const DEFAULT_BOTTOM_HEIGHT: f32 = 175.0;
pub const DEFAULT_CAMERA_SPEED: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BottomTab {
    #[default]
    Browser,
    Console,
    Stats,
}

impl BottomTab {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Console => "console",
            Self::Stats => "stats",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value {
            "console" => Self::Console,
            "stats" => Self::Stats,
            _ => Self::Browser,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Browser => "Content Browser",
            Self::Console => "Console",
            Self::Stats => "Stats",
        }
    }
}

/// User-scoped persisted layout & comfort preferences.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorLayout {
    pub left_width: f32,
    pub right_width: f32,
    pub bottom_height: f32,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    pub bottom_collapsed: bool,
    pub bottom_tab: BottomTab,
    pub ui_scale: f32,
    pub camera_speed: f32,
    pub show_stats_hud: bool,
}

impl Default for EditorLayout {
    fn default() -> Self {
        Self {
            left_width: DEFAULT_LEFT_WIDTH,
            right_width: DEFAULT_RIGHT_WIDTH,
            bottom_height: DEFAULT_BOTTOM_HEIGHT,
            left_collapsed: false,
            right_collapsed: false,
            bottom_collapsed: false,
            bottom_tab: BottomTab::Browser,
            ui_scale: 1.0,
            camera_speed: DEFAULT_CAMERA_SPEED,
            show_stats_hud: true,
        }
    }
}

impl EditorLayout {
    pub fn sanitized(mut self) -> Self {
        self.left_width = clamp_finite(self.left_width, 160.0, 420.0, DEFAULT_LEFT_WIDTH);
        self.right_width = clamp_finite(self.right_width, 240.0, 520.0, DEFAULT_RIGHT_WIDTH);
        self.bottom_height = clamp_finite(self.bottom_height, 110.0, 360.0, DEFAULT_BOTTOM_HEIGHT);
        self.ui_scale = clamp_finite(self.ui_scale, 0.75, 2.0, 1.0);
        self.camera_speed = clamp_finite(self.camera_speed, 1.0, 80.0, DEFAULT_CAMERA_SPEED);
        self
    }

    pub fn to_json(&self) -> String {
        let s = self.clone().sanitized();
        format!(
            "{{\n  \"version\": 1,\n  \"left_width\": {:.1},\n  \"right_width\": {:.1},\n  \"bottom_height\": {:.1},\n  \"left_collapsed\": {},\n  \"right_collapsed\": {},\n  \"bottom_collapsed\": {},\n  \"bottom_tab\": \"{}\",\n  \"ui_scale\": {:.2},\n  \"camera_speed\": {:.1},\n  \"show_stats_hud\": {}\n}}\n",
            s.left_width,
            s.right_width,
            s.bottom_height,
            s.left_collapsed,
            s.right_collapsed,
            s.bottom_collapsed,
            s.bottom_tab.as_str(),
            s.ui_scale,
            s.camera_speed,
            s.show_stats_hud,
        )
    }

    /// Parses JSON text strictly enough to reject corrupt documents while falling back safely.
    pub fn parse_json(text: &str) -> Result<Self, &'static str> {
        let trimmed = text.trim();
        let inner = trimmed
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .ok_or("layout JSON must be an object")?;
        let mut out = Self::default();
        let mut found_any = false;
        for entry in inner.split(',') {
            let entry = entry.trim();
            if entry.is_empty() {
                continue;
            }
            let Some((raw_key, raw_val)) = entry.split_once(':') else {
                return Err("malformed key:value pair");
            };
            let key = raw_key
                .trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .ok_or("layout key must be quoted")?;
            let val = raw_val.trim();
            found_any = true;
            match key {
                "version" => {
                    let _ = val.parse::<u32>().map_err(|_| "invalid version")?;
                }
                "left_width" => out.left_width = parse_f32(val)?,
                "right_width" => out.right_width = parse_f32(val)?,
                "bottom_height" => out.bottom_height = parse_f32(val)?,
                "left_collapsed" => out.left_collapsed = parse_bool(val)?,
                "right_collapsed" => out.right_collapsed = parse_bool(val)?,
                "bottom_collapsed" => out.bottom_collapsed = parse_bool(val)?,
                "bottom_tab" => {
                    let s = val
                        .strip_prefix('"')
                        .and_then(|s| s.strip_suffix('"'))
                        .ok_or("bottom_tab must be string")?;
                    out.bottom_tab = BottomTab::from_str_lossy(s);
                }
                "ui_scale" => out.ui_scale = parse_f32(val)?,
                "camera_speed" => out.camera_speed = parse_f32(val)?,
                "show_stats_hud" => out.show_stats_hud = parse_bool(val)?,
                _ => {
                    // Forward-compatible: ignore unknown future keys.
                }
            }
        }
        if !found_any {
            return Err("empty layout JSON");
        }
        Ok(out.sanitized())
    }

    pub fn load_from_path(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| Self::parse_json(&text).ok())
            .unwrap_or_default()
    }

    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, self.to_json())?;
        std::fs::rename(&tmp, path)
    }

    pub fn load_user_default() -> Self {
        user_settings_path()
            .map(|p| Self::load_from_path(&p))
            .unwrap_or_default()
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn save_user_default(&self) {
        if let Some(path) = user_settings_path() {
            let _ = self.save_to_path(&path);
        }
    }
}

/// Returns the OS-appropriate user-settings path for editor layout preferences.
/// Never resolves inside the project or installation directory.
pub fn user_settings_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(|base| {
                PathBuf::from(base)
                    .join("LuxuryEngine")
                    .join(LAYOUT_FILE_NAME)
            })
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Some(
                PathBuf::from(xdg)
                    .join("luxury-engine")
                    .join(LAYOUT_FILE_NAME),
            );
        }
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|home| {
                PathBuf::from(home)
                    .join(".config")
                    .join("luxury-engine")
                    .join(LAYOUT_FILE_NAME)
            })
    }
}

fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn parse_f32(raw: &str) -> Result<f32, &'static str> {
    let val = raw.parse::<f32>().map_err(|_| "invalid float")?;
    if val.is_finite() {
        Ok(val)
    } else {
        Err("non-finite float")
    }
}

fn parse_bool(raw: &str) -> Result<bool, &'static str> {
    match raw {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err("invalid bool"),
    }
}
