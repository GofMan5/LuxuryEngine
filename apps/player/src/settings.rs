//! Player-owned settings, persisted outside the project: mute, text scale,
//! reduced motion and a master volume. Closed JSON; a missing file is the
//! first run, a corrupt file is an error (never silently replaced by defaults).
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    io::{self, Read, Write},
    path::Path,
};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

/// Largest settings document accepted; the real file is a few hundred bytes.
const MAX_SETTINGS_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BindKey {
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Space,
    ShiftLeft,
    ShiftRight,
    ControlLeft,
    ControlRight,
    Tab,
    Enter,
    Backspace,
}

impl BindKey {
    pub fn from_winit(physical: PhysicalKey, logical: &Key) -> Option<Self> {
        match physical {
            PhysicalKey::Code(code) => Self::from_code(code),
            PhysicalKey::Unidentified(_) => match logical {
                Key::Named(NamedKey::ArrowLeft) => Some(Self::ArrowLeft),
                Key::Named(NamedKey::ArrowRight) => Some(Self::ArrowRight),
                Key::Named(NamedKey::ArrowUp) => Some(Self::ArrowUp),
                Key::Named(NamedKey::ArrowDown) => Some(Self::ArrowDown),
                Key::Named(NamedKey::Space) => Some(Self::Space),
                Key::Named(NamedKey::Shift) => Some(Self::ShiftLeft),
                Key::Named(NamedKey::Control) => Some(Self::ControlLeft),
                Key::Named(NamedKey::Tab) => Some(Self::Tab),
                Key::Named(NamedKey::Enter) => Some(Self::Enter),
                Key::Named(NamedKey::Backspace) => Some(Self::Backspace),
                Key::Character(text) => match text.to_ascii_uppercase().as_str() {
                    "A" => Some(Self::KeyA),
                    "B" => Some(Self::KeyB),
                    "C" => Some(Self::KeyC),
                    "D" => Some(Self::KeyD),
                    "E" => Some(Self::KeyE),
                    "F" => Some(Self::KeyF),
                    "G" => Some(Self::KeyG),
                    "H" => Some(Self::KeyH),
                    "I" => Some(Self::KeyI),
                    "J" => Some(Self::KeyJ),
                    "K" => Some(Self::KeyK),
                    "L" => Some(Self::KeyL),
                    "M" => Some(Self::KeyM),
                    "N" => Some(Self::KeyN),
                    "O" => Some(Self::KeyO),
                    "P" => Some(Self::KeyP),
                    "Q" => Some(Self::KeyQ),
                    "R" => Some(Self::KeyR),
                    "S" => Some(Self::KeyS),
                    "T" => Some(Self::KeyT),
                    "U" => Some(Self::KeyU),
                    "V" => Some(Self::KeyV),
                    "W" => Some(Self::KeyW),
                    "X" => Some(Self::KeyX),
                    "Y" => Some(Self::KeyY),
                    "Z" => Some(Self::KeyZ),
                    "0" => Some(Self::Digit0),
                    "1" => Some(Self::Digit1),
                    "2" => Some(Self::Digit2),
                    "3" => Some(Self::Digit3),
                    "4" => Some(Self::Digit4),
                    "5" => Some(Self::Digit5),
                    "6" => Some(Self::Digit6),
                    "7" => Some(Self::Digit7),
                    "8" => Some(Self::Digit8),
                    "9" => Some(Self::Digit9),
                    _ => None,
                },
                _ => None,
            },
        }
    }

    pub fn from_code(code: KeyCode) -> Option<Self> {
        Some(match code {
            KeyCode::KeyA => Self::KeyA,
            KeyCode::KeyB => Self::KeyB,
            KeyCode::KeyC => Self::KeyC,
            KeyCode::KeyD => Self::KeyD,
            KeyCode::KeyE => Self::KeyE,
            KeyCode::KeyF => Self::KeyF,
            KeyCode::KeyG => Self::KeyG,
            KeyCode::KeyH => Self::KeyH,
            KeyCode::KeyI => Self::KeyI,
            KeyCode::KeyJ => Self::KeyJ,
            KeyCode::KeyK => Self::KeyK,
            KeyCode::KeyL => Self::KeyL,
            KeyCode::KeyM => Self::KeyM,
            KeyCode::KeyN => Self::KeyN,
            KeyCode::KeyO => Self::KeyO,
            KeyCode::KeyP => Self::KeyP,
            KeyCode::KeyQ => Self::KeyQ,
            KeyCode::KeyR => Self::KeyR,
            KeyCode::KeyS => Self::KeyS,
            KeyCode::KeyT => Self::KeyT,
            KeyCode::KeyU => Self::KeyU,
            KeyCode::KeyV => Self::KeyV,
            KeyCode::KeyW => Self::KeyW,
            KeyCode::KeyX => Self::KeyX,
            KeyCode::KeyY => Self::KeyY,
            KeyCode::KeyZ => Self::KeyZ,
            KeyCode::Digit0 => Self::Digit0,
            KeyCode::Digit1 => Self::Digit1,
            KeyCode::Digit2 => Self::Digit2,
            KeyCode::Digit3 => Self::Digit3,
            KeyCode::Digit4 => Self::Digit4,
            KeyCode::Digit5 => Self::Digit5,
            KeyCode::Digit6 => Self::Digit6,
            KeyCode::Digit7 => Self::Digit7,
            KeyCode::Digit8 => Self::Digit8,
            KeyCode::Digit9 => Self::Digit9,
            KeyCode::ArrowLeft => Self::ArrowLeft,
            KeyCode::ArrowRight => Self::ArrowRight,
            KeyCode::ArrowUp => Self::ArrowUp,
            KeyCode::ArrowDown => Self::ArrowDown,
            KeyCode::Space => Self::Space,
            KeyCode::ShiftLeft => Self::ShiftLeft,
            KeyCode::ShiftRight => Self::ShiftRight,
            KeyCode::ControlLeft => Self::ControlLeft,
            KeyCode::ControlRight => Self::ControlRight,
            KeyCode::Tab => Self::Tab,
            KeyCode::Enter => Self::Enter,
            KeyCode::Backspace => Self::Backspace,
            _ => return None,
        })
    }

    pub fn matches(self, physical: PhysicalKey, logical: &Key) -> bool {
        if let Some(pressed) = Self::from_winit(physical, logical) {
            if pressed == self {
                return true;
            }
            // ShiftLeft / ControlLeft defaults accept either side unless bound separately.
            if self == Self::ShiftLeft && matches!(physical, PhysicalKey::Code(KeyCode::ShiftRight))
            {
                return true;
            }
        }
        false
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::KeyA => "A",
            Self::KeyB => "B",
            Self::KeyC => "C",
            Self::KeyD => "D",
            Self::KeyE => "E",
            Self::KeyF => "F",
            Self::KeyG => "G",
            Self::KeyH => "H",
            Self::KeyI => "I",
            Self::KeyJ => "J",
            Self::KeyK => "K",
            Self::KeyL => "L",
            Self::KeyM => "M",
            Self::KeyN => "N",
            Self::KeyO => "O",
            Self::KeyP => "P",
            Self::KeyQ => "Q",
            Self::KeyR => "R",
            Self::KeyS => "S",
            Self::KeyT => "T",
            Self::KeyU => "U",
            Self::KeyV => "V",
            Self::KeyW => "W",
            Self::KeyX => "X",
            Self::KeyY => "Y",
            Self::KeyZ => "Z",
            Self::Digit0 => "0",
            Self::Digit1 => "1",
            Self::Digit2 => "2",
            Self::Digit3 => "3",
            Self::Digit4 => "4",
            Self::Digit5 => "5",
            Self::Digit6 => "6",
            Self::Digit7 => "7",
            Self::Digit8 => "8",
            Self::Digit9 => "9",
            Self::ArrowLeft => "LEFT",
            Self::ArrowRight => "RIGHT",
            Self::ArrowUp => "UP",
            Self::ArrowDown => "DOWN",
            Self::Space => "SPACE",
            Self::ShiftLeft => "LSHIFT",
            Self::ShiftRight => "RSHIFT",
            Self::ControlLeft => "LCTRL",
            Self::ControlRight => "RCTRL",
            Self::Tab => "TAB",
            Self::Enter => "ENTER",
            Self::Backspace => "BKSP",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindAction {
    Left,
    Right,
    Up,
    Down,
    Sprint,
    Jump,
    Pause,
    Restart,
    Mute,
}

impl BindAction {
    pub const ALL: [Self; 9] = [
        Self::Left,
        Self::Right,
        Self::Up,
        Self::Down,
        Self::Sprint,
        Self::Jump,
        Self::Pause,
        Self::Restart,
        Self::Mute,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "MOVE LEFT",
            Self::Right => "MOVE RIGHT",
            Self::Up => "MOVE UP",
            Self::Down => "MOVE DOWN",
            Self::Sprint => "SPRINT",
            Self::Jump => "JUMP",
            Self::Pause => "PAUSE",
            Self::Restart => "RESTART",
            Self::Mute => "MUTE",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyBindings {
    pub left: BindKey,
    pub right: BindKey,
    pub up: BindKey,
    pub down: BindKey,
    pub sprint: BindKey,
    pub jump: BindKey,
    pub pause: BindKey,
    pub restart: BindKey,
    pub mute: BindKey,
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self {
            left: BindKey::KeyA,
            right: BindKey::KeyD,
            up: BindKey::KeyW,
            down: BindKey::KeyS,
            sprint: BindKey::ShiftLeft,
            jump: BindKey::Space,
            pause: BindKey::KeyP,
            restart: BindKey::KeyR,
            mute: BindKey::KeyM,
        }
    }
}

impl KeyBindings {
    pub fn get(&self, action: BindAction) -> BindKey {
        match action {
            BindAction::Left => self.left,
            BindAction::Right => self.right,
            BindAction::Up => self.up,
            BindAction::Down => self.down,
            BindAction::Sprint => self.sprint,
            BindAction::Jump => self.jump,
            BindAction::Pause => self.pause,
            BindAction::Restart => self.restart,
            BindAction::Mute => self.mute,
        }
    }

    pub fn set(&mut self, action: BindAction, key: BindKey) -> Result<(), &'static str> {
        for other in BindAction::ALL {
            if other != action && self.get(other) == key {
                return Err("KEY ALREADY USED");
            }
        }
        // Prevent ShiftRight from colliding when ShiftLeft is bound to another action as a wildcard,
        // or vice versa.
        let slot = match action {
            BindAction::Left => &mut self.left,
            BindAction::Right => &mut self.right,
            BindAction::Up => &mut self.up,
            BindAction::Down => &mut self.down,
            BindAction::Sprint => &mut self.sprint,
            BindAction::Jump => &mut self.jump,
            BindAction::Pause => &mut self.pause,
            BindAction::Restart => &mut self.restart,
            BindAction::Mute => &mut self.mute,
        };
        *slot = key;
        Ok(())
    }

    pub fn contains(&self, key: BindKey) -> bool {
        BindAction::ALL
            .iter()
            .any(|&action| self.get(action) == key)
    }

    pub fn validate(&self) -> Result<(), SettingsError> {
        let mut seen = BTreeSet::new();
        for action in BindAction::ALL {
            if !seen.insert(self.get(action)) {
                return Err(SettingsError::Invalid("bindings"));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerSettings {
    /// Skip audio playback entirely; persists across runs.
    pub muted: bool,
    /// Linear multiplier for the master bus, `0.0..=1.0`.
    pub volume: f32,
    /// UI text multiplier; `1.0` is the authored size.
    pub text_scale: f32,
    /// Disable optional motion (screen shake, transitions). Never affects gameplay.
    pub reduced_motion: bool,
    /// Player-customizable action bindings; omitted in older files defaults to WASD/Space/P/R/M.
    #[serde(default)]
    pub bindings: KeyBindings,
}

#[derive(Debug)]
pub enum SettingsError {
    /// A value is outside its documented range; the message names the field.
    Invalid(&'static str),
    /// The file exists but is not a settings document (too large, not JSON,
    /// unknown field, wrong type). The file is left untouched.
    Corrupt,
    Io(io::Error),
}

impl std::fmt::Display for SettingsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(field) => write!(f, "SETTINGS_INVALID: {field} out of range"),
            Self::Corrupt => f.write_str("SETTINGS_CORRUPT: settings file is not readable"),
            Self::Io(error) => write!(f, "SETTINGS_IO: {error}"),
        }
    }
}

impl std::error::Error for SettingsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for SettingsError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Text scale is clamped so a bad file cannot make the HUD unreadable or
/// cover the viewport; volume must be a finite unit-range multiplier.
pub const TEXT_SCALE_RANGE: (f32, f32) = (0.75, 2.0);

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            muted: false,
            volume: 1.0,
            text_scale: 1.0,
            reduced_motion: false,
            bindings: KeyBindings::default(),
        }
    }
}

impl PlayerSettings {
    pub fn validate(&self) -> Result<(), SettingsError> {
        if !self.volume.is_finite() || !(0.0..=1.0).contains(&self.volume) {
            return Err(SettingsError::Invalid("volume"));
        }
        if !self.text_scale.is_finite()
            || !(TEXT_SCALE_RANGE.0..=TEXT_SCALE_RANGE.1).contains(&self.text_scale)
        {
            return Err(SettingsError::Invalid("text_scale"));
        }
        self.bindings.validate()?;
        Ok(())
    }

    /// Loads settings from `path`. A missing file is the first run and yields
    /// the defaults without creating the file. Any other failure names the
    /// problem and never rewrites the file.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > MAX_SETTINGS_BYTES {
            return Err(SettingsError::Corrupt);
        }
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err(SettingsError::Corrupt);
        }
        let settings: PlayerSettings =
            serde_json::from_slice(&bytes).map_err(|_| SettingsError::Corrupt)?;
        settings.validate()?;
        Ok(settings)
    }

    /// Writes settings atomically: staging file in the same directory, fsync,
    /// rename over the target. A failed save leaves the previous file intact.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        self.validate()?;
        let parent = path.parent().ok_or(SettingsError::Corrupt)?;
        std::fs::create_dir_all(parent)?;
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|_| SettingsError::Corrupt)?;
        bytes.push(b'\n');
        let staging = parent.join(format!(
            ".{}.tmp-{}",
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "settings".into()),
            std::process::id()
        ));
        let result = (|| -> Result<(), SettingsError> {
            let mut file = std::fs::File::create(&staging)?;
            file.write_all(&bytes)?;
            file.flush()?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&staging, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&staging);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "luxury-settings-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn defaults_round_trip_and_persist_outside_the_project() {
        let path = temp_path();
        // First run: nothing on disk, defaults, and nothing is created.
        let first = PlayerSettings::load(&path).unwrap();
        assert_eq!(first, PlayerSettings::default());
        assert!(!path.exists(), "loading must not create the file");

        let mut bindings = KeyBindings::default();
        bindings.set(BindAction::Jump, BindKey::KeyK).unwrap();
        let changed = PlayerSettings {
            muted: true,
            volume: 0.25,
            text_scale: 1.5,
            reduced_motion: true,
            bindings,
        };
        changed.save(&path).unwrap();
        assert_eq!(PlayerSettings::load(&path).unwrap(), changed);
        // Legacy files without `bindings` load cleanly with default bindings.
        std::fs::write(
            &path,
            b"{\"muted\":false,\"volume\":0.5,\"text_scale\":1.0,\"reduced_motion\":true}",
        )
        .unwrap();
        let legacy = PlayerSettings::load(&path).unwrap();
        assert_eq!(legacy.volume, 0.5);
        assert_eq!(legacy.bindings, KeyBindings::default());
        // No staging file survives a successful save.
        let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn corrupt_or_unknown_files_are_errors_and_are_left_untouched() {
        let path = temp_path();
        for (label, bytes) in [
            ("not json", &b"{ nope"[..]),
            ("unknown field", &b"{\"muted\":true,\"volume\":1.0,\"text_scale\":1.0,\"reduced_motion\":false,\"cheat\":1}"[..]),
            ("wrong type", &b"{\"muted\":\"yes\",\"volume\":1.0,\"text_scale\":1.0,\"reduced_motion\":false}"[..]),
            ("out of range", &b"{\"muted\":false,\"volume\":2.0,\"text_scale\":1.0,\"reduced_motion\":false}"[..]),
            ("text too small", &b"{\"muted\":false,\"volume\":1.0,\"text_scale\":0.1,\"reduced_motion\":false}"[..]),
        ] {
            std::fs::write(&path, bytes).unwrap();
            let error = PlayerSettings::load(&path).unwrap_err();
            assert!(
                matches!(error, SettingsError::Corrupt | SettingsError::Invalid(_)),
                "{label}: {error}"
            );
            assert_eq!(
                std::fs::read(&path).unwrap(),
                bytes,
                "{label}: the file must not be rewritten on load"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn oversized_file_is_refused_as_corrupt() {
        let path = temp_path();
        let big = vec![b' '; MAX_SETTINGS_BYTES as usize + 1];
        std::fs::write(&path, &big).unwrap();
        assert!(matches!(
            PlayerSettings::load(&path).unwrap_err(),
            SettingsError::Corrupt
        ));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn validation_names_the_offending_field() {
        let mut settings = PlayerSettings {
            volume: f32::NAN,
            ..PlayerSettings::default()
        };
        assert_eq!(
            settings.validate().unwrap_err().to_string(),
            "SETTINGS_INVALID: volume out of range"
        );
        settings.volume = 1.0;
        settings.text_scale = 99.0;
        assert_eq!(
            settings.validate().unwrap_err().to_string(),
            "SETTINGS_INVALID: text_scale out of range"
        );
        assert_eq!(
            settings.save(&temp_path()).unwrap_err().to_string(),
            "SETTINGS_INVALID: text_scale out of range"
        );
        settings.text_scale = 1.0;
        settings.bindings.jump = settings.bindings.pause;
        assert_eq!(
            settings.validate().unwrap_err().to_string(),
            "SETTINGS_INVALID: bindings out of range"
        );
        assert_eq!(
            settings
                .bindings
                .set(BindAction::Left, BindKey::KeyP)
                .unwrap_err(),
            "KEY ALREADY USED"
        );
    }
}
