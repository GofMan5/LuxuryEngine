//! Keyboard-first runtime pause and settings menu state machine.
//! Produces a pure `MenuView` rendered through the bitmap overlay in `hud.rs`
//! with explicit focus order, visible focus indication, settings adjustment,
//! and conflict-free action rebinding.
use crate::settings::{BindAction, BindKey, KeyBindings, PlayerSettings};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

const TEXT_SCALE_STEPS: [f32; 6] = [0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuScreen {
    #[default]
    None,
    Title,
    Pause,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    Ignored,
    Consumed,
    Resume,
    Restart,
    ReturnToTitle,
    Quit,
    SettingsChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    pub label: String,
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuView {
    pub title: &'static str,
    pub rows: Vec<MenuRow>,
    pub scroll_hint: Option<&'static str>,
    pub status: Option<&'static str>,
    pub hint: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuState {
    screen: MenuScreen,
    settings_parent: MenuScreen,
    focus_index: usize,
    capturing: Option<BindAction>,
    status_notice: Option<&'static str>,
}

impl MenuState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn screen(&self) -> MenuScreen {
        self.screen
    }

    pub fn is_open(&self) -> bool {
        self.screen != MenuScreen::None
    }

    pub fn open_title(&mut self) {
        self.screen = MenuScreen::Title;
        self.settings_parent = MenuScreen::Title;
        self.focus_index = 0;
        self.capturing = None;
        self.status_notice = None;
    }

    pub fn open_pause(&mut self) {
        self.screen = MenuScreen::Pause;
        self.settings_parent = MenuScreen::Pause;
        self.focus_index = 0;
        self.capturing = None;
        self.status_notice = None;
    }

    pub fn close(&mut self) {
        self.screen = MenuScreen::None;
        self.focus_index = 0;
        self.capturing = None;
        self.status_notice = None;
    }

    /// Cancels transient rebind capture on focus loss so no partial capture survives alt-tab.
    pub fn clear_transient(&mut self) {
        if self.capturing.take().is_some() {
            self.status_notice = Some("CAPTURE CANCELLED");
        }
    }

    fn item_count(screen: MenuScreen) -> usize {
        match screen {
            MenuScreen::None => 0,
            MenuScreen::Title => 3,
            MenuScreen::Pause => 5,
            MenuScreen::Settings => 4 + BindAction::ALL.len() + 2,
        }
    }

    fn move_focus(&mut self, delta: isize) {
        let count = Self::item_count(self.screen);
        if count == 0 {
            self.focus_index = 0;
            return;
        }
        let current = self.focus_index.min(count - 1) as isize;
        let next = (current + delta).rem_euclid(count as isize) as usize;
        self.focus_index = next;
        self.status_notice = None;
    }

    pub fn handle_key(
        &mut self,
        settings: &mut PlayerSettings,
        physical: PhysicalKey,
        logical: &Key,
        pressed: bool,
        repeat: bool,
        synthetic: bool,
    ) -> MenuEvent {
        if !pressed || synthetic {
            return MenuEvent::Ignored;
        }
        if self.screen == MenuScreen::None {
            if !repeat && is_escape(physical, logical) {
                self.open_pause();
                return MenuEvent::Consumed;
            }
            return MenuEvent::Ignored;
        }

        if let Some(action) = self.capturing {
            if repeat {
                return MenuEvent::Consumed;
            }
            if is_escape(physical, logical) {
                self.capturing = None;
                self.status_notice = Some("CAPTURE CANCELLED");
                return MenuEvent::Consumed;
            }
            if let Some(key) = BindKey::from_winit(physical, logical) {
                match settings.bindings.set(action, key) {
                    Ok(()) => {
                        self.capturing = None;
                        self.status_notice = Some("BINDING SAVED");
                        return MenuEvent::SettingsChanged;
                    }
                    Err(msg) => {
                        self.capturing = None;
                        self.status_notice = Some(msg);
                        return MenuEvent::Consumed;
                    }
                }
            }
            self.capturing = None;
            self.status_notice = Some("UNSUPPORTED KEY");
            return MenuEvent::Consumed;
        }

        if is_escape(physical, logical) {
            if repeat {
                return MenuEvent::Consumed;
            }
            return match self.screen {
                MenuScreen::None => MenuEvent::Ignored,
                MenuScreen::Title => MenuEvent::Consumed,
                MenuScreen::Pause => {
                    self.close();
                    MenuEvent::Resume
                }
                MenuScreen::Settings => {
                    let parent = match self.settings_parent {
                        MenuScreen::Title => MenuScreen::Title,
                        _ => MenuScreen::Pause,
                    };
                    self.screen = parent;
                    self.focus_index = if parent == MenuScreen::Title { 1 } else { 2 };
                    self.status_notice = None;
                    MenuEvent::Consumed
                }
            };
        }

        if is_up(physical, logical) {
            self.move_focus(-1);
            return MenuEvent::Consumed;
        }
        if is_down(physical, logical) || is_tab(physical, logical) {
            self.move_focus(1);
            return MenuEvent::Consumed;
        }
        if is_home(physical, logical) {
            self.focus_index = 0;
            self.status_notice = None;
            return MenuEvent::Consumed;
        }
        if is_end(physical, logical) {
            let count = Self::item_count(self.screen);
            self.focus_index = count.saturating_sub(1);
            self.status_notice = None;
            return MenuEvent::Consumed;
        }

        match self.screen {
            MenuScreen::None => MenuEvent::Ignored,
            MenuScreen::Title => {
                if repeat || !is_activate(physical, logical) {
                    return MenuEvent::Consumed;
                }
                match self.focus_index {
                    0 => {
                        self.close();
                        MenuEvent::Resume
                    }
                    1 => {
                        self.settings_parent = MenuScreen::Title;
                        self.screen = MenuScreen::Settings;
                        self.focus_index = 0;
                        self.status_notice = None;
                        MenuEvent::Consumed
                    }
                    2 => MenuEvent::Quit,
                    _ => MenuEvent::Consumed,
                }
            }
            MenuScreen::Pause => {
                if repeat || !is_activate(physical, logical) {
                    return MenuEvent::Consumed;
                }
                match self.focus_index {
                    0 => {
                        self.close();
                        MenuEvent::Resume
                    }
                    1 => {
                        self.close();
                        MenuEvent::Restart
                    }
                    2 => {
                        self.settings_parent = MenuScreen::Pause;
                        self.screen = MenuScreen::Settings;
                        self.focus_index = 0;
                        self.status_notice = None;
                        MenuEvent::Consumed
                    }
                    3 => {
                        self.open_title();
                        MenuEvent::ReturnToTitle
                    }
                    4 => MenuEvent::Quit,
                    _ => MenuEvent::Consumed,
                }
            }
            MenuScreen::Settings => self.handle_settings_key(settings, physical, logical, repeat),
        }
    }

    fn handle_settings_key(
        &mut self,
        settings: &mut PlayerSettings,
        physical: PhysicalKey,
        logical: &Key,
        repeat: bool,
    ) -> MenuEvent {
        let dir = if is_left(physical, logical) {
            Some(-1i32)
        } else if is_right(physical, logical) {
            Some(1i32)
        } else {
            None
        };
        let activate = !repeat && is_activate(physical, logical);
        match self.focus_index {
            0 => {
                if activate || dir.is_some() {
                    settings.muted = !settings.muted;
                    self.status_notice = None;
                    return MenuEvent::SettingsChanged;
                }
            }
            1 => {
                if let Some(delta) = dir {
                    let current = (settings.volume * 10.0).round() as i32;
                    let next = (current + delta).clamp(0, 10) as f32 / 10.0;
                    if (next - settings.volume).abs() > 0.001 {
                        settings.volume = next;
                        self.status_notice = None;
                        return MenuEvent::SettingsChanged;
                    }
                }
            }
            2 => {
                if let Some(delta) = dir {
                    let current_idx = TEXT_SCALE_STEPS
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            (**a - settings.text_scale)
                                .abs()
                                .total_cmp(&(**b - settings.text_scale).abs())
                        })
                        .map(|(idx, _)| idx)
                        .unwrap_or(1);
                    let next_idx = (current_idx as i32 + delta)
                        .clamp(0, TEXT_SCALE_STEPS.len() as i32 - 1)
                        as usize;
                    let next_scale = TEXT_SCALE_STEPS[next_idx];
                    if (next_scale - settings.text_scale).abs() > 0.001 {
                        settings.text_scale = next_scale;
                        self.status_notice = None;
                        return MenuEvent::SettingsChanged;
                    }
                }
            }
            3 => {
                if activate || dir.is_some() {
                    settings.reduced_motion = !settings.reduced_motion;
                    self.status_notice = None;
                    return MenuEvent::SettingsChanged;
                }
            }
            idx if (4..4 + BindAction::ALL.len()).contains(&idx) => {
                if activate {
                    self.capturing = Some(BindAction::ALL[idx - 4]);
                    self.status_notice = Some("PRESS KEY TO BIND");
                    return MenuEvent::Consumed;
                }
            }
            13 => {
                if activate {
                    settings.bindings = KeyBindings::default();
                    self.status_notice = Some("CONTROLS RESET");
                    return MenuEvent::SettingsChanged;
                }
            }
            14 if activate => {
                let parent = match self.settings_parent {
                    MenuScreen::Title => MenuScreen::Title,
                    _ => MenuScreen::Pause,
                };
                self.screen = parent;
                self.focus_index = if parent == MenuScreen::Title { 1 } else { 2 };
                self.status_notice = None;
                return MenuEvent::Consumed;
            }
            _ => {}
        }
        MenuEvent::Consumed
    }

    pub fn view(&self, settings: &PlayerSettings) -> Option<MenuView> {
        match self.screen {
            MenuScreen::None => None,
            MenuScreen::Title => {
                let labels = ["PLAY", "SETTINGS", "QUIT"];
                let rows = labels
                    .iter()
                    .enumerate()
                    .map(|(idx, label)| MenuRow {
                        label: (*label).to_owned(),
                        focused: idx == self.focus_index,
                    })
                    .collect();
                Some(MenuView {
                    title: "LUXURY ENGINE",
                    rows,
                    scroll_hint: None,
                    status: self.status_notice,
                    hint: "UP/DOWN FOCUS  ENTER SELECT",
                })
            }
            MenuScreen::Pause => {
                let labels = ["RESUME", "RESTART", "SETTINGS", "TITLE", "QUIT"];
                let rows = labels
                    .iter()
                    .enumerate()
                    .map(|(idx, label)| MenuRow {
                        label: (*label).to_owned(),
                        focused: idx == self.focus_index,
                    })
                    .collect();
                Some(MenuView {
                    title: "PAUSED",
                    rows,
                    scroll_hint: None,
                    status: self.status_notice,
                    hint: "UP/DOWN FOCUS  ENTER SELECT  ESC RESUME",
                })
            }
            MenuScreen::Settings => {
                let mut all_rows = Vec::with_capacity(Self::item_count(MenuScreen::Settings));
                all_rows.push(format!(
                    "MUTED: {}",
                    if settings.muted { "ON" } else { "OFF" }
                ));
                let vol_pct = (settings.volume * 100.0).round() as u32;
                all_rows.push(format!("VOLUME: < {vol_pct}% >"));
                all_rows.push(format!("TEXT SCALE: < {:.2} >", settings.text_scale));
                all_rows.push(format!(
                    "REDUCED MOTION: {}",
                    if settings.reduced_motion { "ON" } else { "OFF" }
                ));
                for action in BindAction::ALL {
                    if self.capturing == Some(action) {
                        all_rows.push(format!("{}: PRESS KEY", action.label()));
                    } else {
                        all_rows.push(format!(
                            "{}: {}",
                            action.label(),
                            settings.bindings.get(action).label()
                        ));
                    }
                }
                all_rows.push("RESET CONTROLS".to_owned());
                all_rows.push("BACK".to_owned());

                const MAX_VISIBLE_ROWS: usize = 7;
                let total = all_rows.len();
                let focus = self.focus_index.min(total - 1);
                let start = focus
                    .saturating_sub(MAX_VISIBLE_ROWS / 2)
                    .min(total.saturating_sub(MAX_VISIBLE_ROWS));
                let end = (start + MAX_VISIBLE_ROWS).min(total);
                let rows = (start..end)
                    .map(|idx| MenuRow {
                        label: all_rows[idx].clone(),
                        focused: idx == focus,
                    })
                    .collect();
                let scroll_hint = if start > 0 && end < total {
                    Some("MORE ABOVE/BELOW")
                } else if start > 0 {
                    Some("MORE ABOVE")
                } else if end < total {
                    Some("MORE BELOW")
                } else {
                    None
                };
                let hint = if self.capturing.is_some() {
                    "PRESS KEY TO BIND  ESC CANCEL"
                } else {
                    "UP/DOWN FOCUS  LEFT/RIGHT ADJUST  ESC BACK"
                };
                Some(MenuView {
                    title: "SETTINGS",
                    rows,
                    scroll_hint,
                    status: self.status_notice,
                    hint,
                })
            }
        }
    }
}

fn is_escape(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::Escape))
        || matches!(logical, Key::Named(NamedKey::Escape))
}

fn is_up(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::ArrowUp))
        || matches!(logical, Key::Named(NamedKey::ArrowUp))
}

fn is_down(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::ArrowDown))
        || matches!(logical, Key::Named(NamedKey::ArrowDown))
}

fn is_left(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::ArrowLeft))
        || matches!(logical, Key::Named(NamedKey::ArrowLeft))
}

fn is_right(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::ArrowRight))
        || matches!(logical, Key::Named(NamedKey::ArrowRight))
}

fn is_tab(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::Tab))
        || matches!(logical, Key::Named(NamedKey::Tab))
}

fn is_home(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::Home))
        || matches!(logical, Key::Named(NamedKey::Home))
}

fn is_end(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::End))
        || matches!(logical, Key::Named(NamedKey::End))
}

fn is_activate(physical: PhysicalKey, logical: &Key) -> bool {
    matches!(physical, PhysicalKey::Code(KeyCode::Enter | KeyCode::Space))
        || matches!(logical, Key::Named(NamedKey::Enter | NamedKey::Space))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(menu: &mut MenuState, settings: &mut PlayerSettings, code: KeyCode) -> MenuEvent {
        let logical = Key::Unidentified(winit::keyboard::NativeKey::Unidentified);
        menu.handle_key(
            settings,
            PhysicalKey::Code(code),
            &logical,
            true,
            false,
            false,
        )
    }

    #[test]
    fn pause_and_settings_navigation_adjust_and_rebind() {
        let mut settings = PlayerSettings::default();
        let mut menu = MenuState::new();
        assert!(!menu.is_open());

        // Escape opens Pause menu.
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Escape),
            MenuEvent::Consumed
        );
        assert_eq!(menu.screen(), MenuScreen::Pause);

        // Move focus Down -> Down -> Settings -> Enter opens Settings.
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        press(&mut menu, &mut settings, KeyCode::Enter);
        assert_eq!(menu.screen(), MenuScreen::Settings);

        // Toggle muted.
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Enter),
            MenuEvent::SettingsChanged
        );
        assert!(settings.muted);

        // Adjust volume down twice (1.0 -> 0.8).
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::ArrowLeft),
            MenuEvent::SettingsChanged
        );
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::ArrowLeft),
            MenuEvent::SettingsChanged
        );
        assert!((settings.volume - 0.8).abs() < 0.01);

        // Adjust text_scale up (1.0 -> 1.25).
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::ArrowRight),
            MenuEvent::SettingsChanged
        );
        assert_eq!(settings.text_scale, 1.25);

        // Toggle reduced_motion.
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Enter),
            MenuEvent::SettingsChanged
        );
        assert!(settings.reduced_motion);

        // Focus Jump (index 9: 4 settings + 5 actions before Jump = index 9).
        for _ in 0..6 {
            press(&mut menu, &mut settings, KeyCode::ArrowDown);
        }
        press(&mut menu, &mut settings, KeyCode::Enter);
        // Reject duplicate key (KeyP is bound to Pause).
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::KeyP),
            MenuEvent::Consumed
        );
        assert_eq!(settings.bindings.jump, BindKey::Space);
        assert_eq!(
            menu.view(&settings).unwrap().status,
            Some("KEY ALREADY USED")
        );

        // Bind Jump to KeyK.
        press(&mut menu, &mut settings, KeyCode::Enter);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::KeyK),
            MenuEvent::SettingsChanged
        );
        assert_eq!(settings.bindings.jump, BindKey::KeyK);

        // Focus loss during capture cancels cleanly without changing bindings.
        press(&mut menu, &mut settings, KeyCode::Enter);
        menu.clear_transient();
        assert_eq!(
            menu.view(&settings).unwrap().status,
            Some("CAPTURE CANCELLED")
        );

        // Reset Controls restores defaults.
        press(&mut menu, &mut settings, KeyCode::End); // Back
        press(&mut menu, &mut settings, KeyCode::ArrowUp); // Reset Controls
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Enter),
            MenuEvent::SettingsChanged
        );
        assert_eq!(settings.bindings, KeyBindings::default());

        // Escape goes Settings -> Pause, then Escape resumes.
        press(&mut menu, &mut settings, KeyCode::Escape);
        assert_eq!(menu.screen(), MenuScreen::Pause);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Escape),
            MenuEvent::Resume
        );
        assert!(!menu.is_open());
    }

    #[test]
    fn title_screen_navigates_to_settings_back_and_play_or_quit() {
        let mut settings = PlayerSettings::default();
        let mut menu = MenuState::new();
        menu.open_title();
        assert_eq!(menu.screen(), MenuScreen::Title);
        assert_eq!(menu.view(&settings).unwrap().title, "LUXURY ENGINE");
        // Escape on Title does not quit accidentally.
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Escape),
            MenuEvent::Consumed
        );
        assert_eq!(menu.screen(), MenuScreen::Title);

        // Down -> Settings -> Enter opens Settings; Back returns to Title.
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        press(&mut menu, &mut settings, KeyCode::Enter);
        assert_eq!(menu.screen(), MenuScreen::Settings);
        press(&mut menu, &mut settings, KeyCode::End);
        press(&mut menu, &mut settings, KeyCode::Enter);
        assert_eq!(menu.screen(), MenuScreen::Title);

        // Home -> Play starts game.
        press(&mut menu, &mut settings, KeyCode::Home);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Enter),
            MenuEvent::Resume
        );
        assert!(!menu.is_open());

        // Pause -> Title returns to Title screen.
        menu.open_pause();
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        press(&mut menu, &mut settings, KeyCode::ArrowDown);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Enter),
            MenuEvent::ReturnToTitle
        );
        assert_eq!(menu.screen(), MenuScreen::Title);
        press(&mut menu, &mut settings, KeyCode::End);
        assert_eq!(
            press(&mut menu, &mut settings, KeyCode::Enter),
            MenuEvent::Quit
        );
    }
}
