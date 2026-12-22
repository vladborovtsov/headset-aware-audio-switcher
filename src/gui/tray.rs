//! The tray icon: a coloured dot (green = headset connected, grey = none, amber = paused) with a
//! small menu. Events are forwarded to the app over a channel and wake the (possibly hidden)
//! window so they are handled promptly.

use std::sync::mpsc::Sender;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    TogglePause,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Idle,
    Connected,
    Paused,
}

const SIZE: u32 = 32;

/// RGBA pixels of a filled, anti-aliased circle.
pub fn icon_rgba(kind: IconKind) -> Vec<u8> {
    let (r, g, b) = match kind {
        IconKind::Connected => (46u8, 160u8, 67u8),
        IconKind::Idle => (140, 140, 140),
        IconKind::Paused => (210, 150, 30),
    };
    let c = (SIZE as f32 - 1.0) / 2.0;
    let radius = SIZE as f32 / 2.0 - 2.0;
    let mut out = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            let alpha = (radius + 0.5 - d).clamp(0.0, 1.0);
            out.extend_from_slice(&[r, g, b, (alpha * 255.0) as u8]);
        }
    }
    out
}

fn icon(kind: IconKind) -> Result<Icon, String> {
    Icon::from_rgba(icon_rgba(kind), SIZE, SIZE).map_err(|e| format!("tray icon: {e}"))
}

pub struct Tray {
    icon: TrayIcon,
    pause_item: CheckMenuItem,
    kind: IconKind,
    tooltip: String,
}

impl Tray {
    /// Create the icon on the calling (UI) thread. `ctx` is repainted whenever the user clicks it.
    pub fn new(ctx: egui::Context, tx: Sender<TrayAction>) -> Result<Self, String> {
        let show = MenuItem::with_id("show", "Show window", true, None);
        let pause = CheckMenuItem::with_id("pause", "Pause switching", true, false, None);
        let quit = MenuItem::with_id("quit", "Quit", true, None);
        let menu = Menu::new();
        menu.append(&show).map_err(|e| e.to_string())?;
        menu.append(&pause).map_err(|e| e.to_string())?;
        menu.append(&PredefinedMenuItem::separator()).map_err(|e| e.to_string())?;
        menu.append(&quit).map_err(|e| e.to_string())?;

        let (menu_tx, menu_ctx) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let action = match e.id.0.as_str() {
                "show" => TrayAction::Show,
                "pause" => TrayAction::TogglePause,
                "quit" => TrayAction::Quit,
                _ => return,
            };
            let _ = menu_tx.send(action);
            menu_ctx.request_repaint();
        })));
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            let open = matches!(
                e,
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                    | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
            );
            if open {
                let _ = tx.send(TrayAction::Show);
                ctx.request_repaint();
            }
        }));

        let tooltip = "Headset-aware audio switcher".to_string();
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(&tooltip)
            .with_icon(icon(IconKind::Idle)?)
            .build()
            .map_err(|e| format!("cannot create the tray icon: {e}"))?;
        Ok(Self { icon, pause_item: pause, kind: IconKind::Idle, tooltip })
    }

    /// The window the icon belongs to, needed to attach a notification to it.
    pub fn window_handle(&self) -> isize {
        self.icon.window_handle() as isize
    }

    /// Bring the icon, tooltip and menu check mark in line with the current state.
    pub fn update(&mut self, kind: IconKind, tooltip: &str, paused: bool) {
        if self.kind != kind {
            if let Ok(i) = icon(kind) {
                let _ = self.icon.set_icon(Some(i));
                self.kind = kind;
            }
        }
        if self.tooltip != tooltip {
            let _ = self.icon.set_tooltip(Some(tooltip));
            self.tooltip = tooltip.to_string();
        }
        if self.pause_item.is_checked() != paused {
            self.pause_item.set_checked(paused);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_a_coloured_dot_with_transparent_corners() {
        for kind in [IconKind::Idle, IconKind::Connected, IconKind::Paused] {
            let px = icon_rgba(kind);
            assert_eq!(px.len(), (SIZE * SIZE * 4) as usize);
            assert_eq!(px[3], 0, "corner is transparent");
            let mid = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
            assert_eq!(px[mid + 3], 255, "centre is opaque");
        }
        let green = icon_rgba(IconKind::Connected);
        let grey = icon_rgba(IconKind::Idle);
        let mid = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
        assert_ne!(green[mid..mid + 3], grey[mid..mid + 3]);
    }
}
