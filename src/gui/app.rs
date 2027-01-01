//! The eframe application: owns the engine, the tray icon and the update state, and turns the
//! view's actions into effects.

use crate::args::Args;
use crate::autostart;
use crate::cloak::Cloak;
use crate::notify::{Notice, Notifier};
use crate::tray::{IconKind, Tray, TrayAction};
use crate::view::{self, Action, HiddenStart, UpdateUi, ViewModel};
use eframe::egui;
use headset_aware_audio_switcher::engine::{self, EngineConfig, EngineHandle, Notify, Sink, Status};
use headset_aware_audio_switcher::event::Command;
use headset_aware_audio_switcher::detect::DetectConfig;
use headset_aware_audio_switcher::dongle::DongleNames;
use headset_aware_audio_switcher::poller::PollConfig;
use headset_aware_audio_switcher::pulse::PulseConfig;
use headset_aware_audio_switcher::store::Flag;
use headset_aware_audio_switcher::update::{self, ExeKind};
use headset_aware_audio_switcher::update_task::{self, UpdateEvent};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct App {
    engine: Option<EngineHandle>,
    status: Status,
    update: Arc<Mutex<UpdateUi>>,
    autostart: bool,
    start_minimized: bool,
    notify_on_start: bool,
    notify_on_switch: bool,
    /// None without a tray icon, which the notifications are attached to.
    notifier: Option<Notifier>,
    /// Number of the last output switch that was seen (see `Status::switched`).
    seen_switch: u64,
    /// Set while a minimized start is under way.
    hiding: Option<HiddenStart>,
    /// Keeps the window invisible until it is hidden.
    cloak: Option<Cloak>,
    message: Option<String>,
    tray: Option<Tray>,
    tray_rx: Receiver<TrayAction>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: &Args) -> Result<Self, String> {
        let ctx = cc.egui_ctx.clone();
        add_system_font(&ctx);

        let notify_ctx = ctx.clone();
        let notify: Notify = Arc::new(move || notify_ctx.request_repaint());
        let sink: Sink = Arc::new(|_| {}); // the window shows the log from the engine's status
        let cfg = EngineConfig {
            names: DongleNames { ps_link: args.adapter_name.clone(), ps_pulse: args.pulse_name.clone(), pdp_ps4: args.pdp_ps4_name.clone(), pdp_ps5: args.pdp_ps5_name.clone() },
            detect: DetectConfig {
                poll: PollConfig { interval: Duration::from_millis(250), debounce: 2 },
                pulse: PulseConfig::default(),
                pdp_debounce: headset_aware_audio_switcher::pdp::DEFAULT_DEBOUNCE,
            },
        };
        let engine = engine::start(cfg, sink, notify)?;

        let (tx, tray_rx) = channel();
        // The app still works without a tray icon (e.g. a shell without a notification area), but
        // then closing the window must not hide it where nobody can find it.
        let tray = Tray::new(ctx.clone(), tx).map_err(|e| eprintln!("{e}")).ok();

        let update = Arc::new(Mutex::new(UpdateUi::Idle));
        let (upd, upd_ctx) = (update.clone(), ctx);
        update_task::spawn_background_check(move |event| {
            if let UpdateEvent::Available(v) = event {
                let mut u = upd.lock().unwrap_or_else(|e| e.into_inner());
                if matches!(*u, UpdateUi::Idle | UpdateUi::UpToDate) {
                    *u = UpdateUi::Available(v.to_string());
                }
                upd_ctx.request_repaint();
            }
        });

        let start_minimized = Flag::start_minimized().is_set();
        let hide_now = args.minimized || start_minimized;
        // Without a tray icon the window ends up on the taskbar instead, so it is not cloaked.
        let cloak = if hide_now && tray.is_some() { Cloak::new(cc) } else { None };
        // `--minimized` is what the "Start with Windows" shortcut passes: only that start is
        // announced, not one the user made by hand.
        let notify_on_start = Flag::notify_on_start().is_set();
        let notifier = tray.as_ref().map(|t| Notifier::new(t.window_handle()));
        if let Some(n) = notifier.as_ref().filter(|_| args.minimized && notify_on_start) {
            n.show(Notice::started());
        }

        Ok(Self {
            engine: Some(engine),
            start_minimized,
            notify_on_start,
            notify_on_switch: Flag::notify_on_switch().is_set(),
            notifier,
            seen_switch: 0,
            hiding: hide_now.then(HiddenStart::default),
            cloak,
            status: Status::default(),
            update,
            autostart: autostart::is_enabled(),
            message: None,
            tray,
            tray_rx,
        })
    }

    fn send(&self, command: Command) {
        if let Some(e) = &self.engine {
            e.send(command);
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.hiding = None;
        if let Some(c) = self.cloak.take() {
            c.lift();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    /// Stop everything and exit. The tray icon is removed first, otherwise Windows keeps a dead
    /// icon around until the mouse passes over it.
    fn quit(&mut self) -> ! {
        self.tray = None;
        if let Some(e) = self.engine.take() {
            e.quit();
        }
        std::process::exit(0);
    }

    fn run_update_job(&self, ctx: &egui::Context, install: bool) {
        {
            let mut u = self.update.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*u, UpdateUi::Checking | UpdateUi::Installing) {
                return;
            }
            *u = if install { UpdateUi::Installing } else { UpdateUi::Checking };
        }
        let (state, ctx) = (self.update.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = match update_task::check_now() {
                Err(e) => UpdateUi::Failed(e),
                Ok(None) => UpdateUi::UpToDate,
                Ok(Some(release)) if !install => UpdateUi::Available(release.version.to_string()),
                Ok(Some(release)) => match update_task::install(&release, ExeKind::Gui) {
                    Ok(_) => UpdateUi::Installed(release.version.to_string()),
                    Err(e) => UpdateUi::Failed(e),
                },
            };
            *state.lock().unwrap_or_else(|e| e.into_inner()) = result;
            ctx.request_repaint();
        });
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::SetReturnDevice(id) => self.send(Command::SetReturnDevice(id)),
            Action::Pause(p) => self.send(Command::Pause(p)),
            Action::SetAutostart(on) => {
                match autostart::set_enabled(on) {
                    Ok(()) => self.message = None,
                    Err(e) => self.message = Some(format!("Start with Windows: {e}")),
                }
                self.autostart = autostart::is_enabled();
            }
            Action::SetStartMinimized(on) => {
                let flag = Flag::start_minimized();
                match flag.set(on) {
                    Ok(()) => self.message = None,
                    Err(e) => self.message = Some(format!("Start minimized: {e}")),
                }
                self.start_minimized = flag.is_set();
            }
            Action::SetNotifyOnStart(on) => {
                let flag = Flag::notify_on_start();
                match flag.set(on) {
                    Ok(()) => self.message = None,
                    Err(e) => self.message = Some(format!("Start notification: {e}")),
                }
                self.notify_on_start = flag.is_set();
            }
            Action::SetNotifyOnSwitch(on) => {
                let flag = Flag::notify_on_switch();
                match flag.set(on) {
                    Ok(()) => self.message = None,
                    Err(e) => self.message = Some(format!("Switch notification: {e}")),
                }
                self.notify_on_switch = flag.is_set();
            }
            Action::CheckUpdate => self.run_update_job(ctx, false),
            Action::InstallUpdate => self.run_update_job(ctx, true),
            Action::HideToTray => self.hide(ctx),
            Action::Quit => self.quit(),
        }
    }

    fn hide(&self, ctx: &egui::Context) {
        if self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
    }

    /// Show a notification for an output switch that has not been seen yet.
    fn announce_switch(&mut self) {
        let Some((number, switched)) = &self.status.switched else { return };
        if *number == self.seen_switch {
            return;
        }
        self.seen_switch = *number;
        if let Some(n) = self.notifier.as_ref().filter(|_| self.notify_on_switch) {
            n.show(Notice::switched(switched));
        }
    }

    fn sync_tray(&mut self) {
        let Some(tray) = self.tray.as_mut() else { return };
        let connected = self.status.active.is_some();
        let kind = if self.status.paused {
            IconKind::Paused
        } else if connected {
            IconKind::Connected
        } else {
            IconKind::Idle
        };
        let mut tip = format!("Headset-aware audio switcher\n{}", view::headset_line(&self.status).0);
        if self.status.paused {
            tip.push_str(" (paused)");
        }
        tip.truncate(120);
        tray.update(kind, &tip, self.status.paused);
    }
}

impl eframe::App for App {
    /// Runs before every frame and also while the window is hidden (a tray click or a status
    /// change requests a repaint), so everything that must work from the tray lives here.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(e) = &self.engine {
            self.status = e.status();
        }
        // The window has been told to hide in an earlier frame, so it can be uncloaked.
        if self.hiding.is_none() {
            if let Some(c) = self.cloak.take() {
                c.lift();
            }
        }
        while let Ok(action) = self.tray_rx.try_recv() {
            match action {
                TrayAction::Show => self.show_window(ctx),
                TrayAction::TogglePause => self.send(Command::Pause(!self.status.paused)),
                TrayAction::Quit => self.quit(),
            }
        }
        // The window's close button hides it; "Quit" (window or tray) really quits.
        if ctx.input(|i| i.viewport().close_requested()) && self.tray.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        self.sync_tray();
        self.announce_switch();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let update = self.update.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let vm = ViewModel {
            status: &self.status,
            version: update::VERSION,
            update: &update,
            autostart: self.autostart,
            start_minimized: self.start_minimized,
            notify_on_start: self.notify_on_start,
            notify_on_switch: self.notify_on_switch,
            message: self.message.as_deref(),
        };
        let actions = view::show(ui, &vm);
        let ctx = ui.ctx().clone();
        // Starting minimized (see `HiddenStart`).
        if let Some(start) = self.hiding.as_mut() {
            if start.should_hide(ctx.cumulative_frame_nr()) {
                self.hiding = None;
                self.hide(&ctx);
            }
            ctx.request_repaint();
        }
        for a in actions {
            self.apply(&ctx, a);
        }
    }
}

/// egui's bundled font covers Latin and Cyrillic, but device names can contain anything. Add
/// Segoe UI (shipped with Windows, not bundled here) as a fallback when it is there.
fn add_system_font(ctx: &egui::Context) {
    let Some(windir) = std::env::var_os("WINDIR") else { return };
    let Ok(bytes) = std::fs::read(std::path::Path::new(&windir).join("Fonts").join("segoeui.ttf")) else { return };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("segoe-ui".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(list) = fonts.families.get_mut(&family) {
            list.push("segoe-ui".to_owned());
        }
    }
    ctx.set_fonts(fonts);
}
