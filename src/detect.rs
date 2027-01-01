//! Runs one detector per dongle kind, each on its own thread, and reports their state changes.
//!
//! The detectors are very different (the PlayStation Link adapter is polled, the PULSE dongle is
//! listened to) but all end up as "dongle X now has / has no headset", which is all the rest of
//! the program needs.

use crate::dongle::{DongleId, DongleKind};
use crate::headset::HeadsetState;
use crate::poller::{self, PollConfig};
use crate::input;
use crate::pdp::PdpDecoder;
use crate::pulse::{self, PulseConfig};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread::JoinHandle;

#[derive(Debug, Clone, Copy)]
pub struct DetectConfig {
    pub poll: PollConfig,
    pub pulse: PulseConfig,
    /// PDP guitar: identical reports needed in a row to accept a plug/unplug.
    pub pdp_debounce: u32,
}

/// What a detector thread reports.
pub enum Detected<'a> {
    /// The state of a dongle model (several dongles of one model are merged): for display.
    Headset(DongleKind, &'a HeadsetState),
    /// Whether a headset is connected to one particular dongle: what the switching follows.
    /// Reported for every state change of that dongle, and with `false` when it goes away.
    Unit(DongleId, bool),
}

/// Called from a detector thread for every change.
pub type OnChange = Arc<dyn Fn(Detected<'_>) + Send + Sync>;

/// The id of a dongle named by [`crate::input_units`].
fn unit_id(kind: DongleKind, unit: &str) -> DongleId {
    DongleId::new(kind, crate::unit_key(kind, unit).unwrap_or_default())
}

/// Start a detector for every known dongle. They stop when `stop` is set; join the handles to wait.
pub fn spawn(cfg: DetectConfig, stop: Arc<AtomicBool>, on_change: OnChange) -> Vec<JoinHandle<()>> {
    DongleKind::ALL
        .into_iter()
        .map(|kind| {
            let (stop, on_change) = (stop.clone(), on_change.clone());
            std::thread::spawn(move || match kind {
                DongleKind::PsLink => {
                    poller::run(&mut crate::open_hid, &cfg.poll, &stop, &mut |s| {
                        // The dongle first, as `run_units` does: the other order would apply the
                        // switching rules once more with a headset that is already gone.
                        on_change(Detected::Unit(DongleId::of(kind), s.connected));
                        on_change(Detected::Headset(kind, s));
                    });
                }
                // The dongles that push reports: every unit of the model is listened to on its own.
                DongleKind::PsPulse => input::run_units(
                    &|| crate::input_units(kind),
                    &|unit, flag, cb| pulse::run(&mut || crate::open_input_unit(kind, unit), &cfg.pulse, flag, cb),
                    &stop,
                    &|s| on_change(Detected::Headset(kind, s)),
                    &|unit, connected| on_change(Detected::Unit(unit_id(kind, unit), connected)),
                ),
                DongleKind::PdpGuitarPs4 | DongleKind::PdpGuitarPs5 => input::run_units(
                    &|| crate::input_units(kind),
                    &|unit, flag, cb| {
                        let mut dec = PdpDecoder::new(cfg.pdp_debounce);
                        input::run(&mut || crate::open_input_unit(kind, unit), &mut dec, flag, cb);
                    },
                    &stop,
                    &|s| on_change(Detected::Headset(kind, s)),
                    &|unit, connected| on_change(Detected::Unit(unit_id(kind, unit), connected)),
                ),
            })
        })
        .collect()
}
