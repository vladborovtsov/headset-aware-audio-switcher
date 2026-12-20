//! Runs one detector per dongle kind, each on its own thread, and reports their state changes.
//!
//! The detectors are very different (the PlayStation Link adapter is polled, the PULSE dongle is
//! listened to) but both end up as "dongle X now has / has no headset", which is all the rest of
//! the program needs.

use crate::dongle::DongleKind;
use crate::headset::HeadsetState;
use crate::poller::{self, PollConfig};
use crate::pulse::{self, PulseConfig};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread::JoinHandle;

#[derive(Debug, Clone, Copy)]
pub struct DetectConfig {
    pub poll: PollConfig,
    pub pulse: PulseConfig,
}

/// Called from a detector thread for every change.
pub type OnChange = Arc<dyn Fn(DongleKind, &HeadsetState) + Send + Sync>;

/// Start a detector for every known dongle. They stop when `stop` is set; join the handles to wait.
pub fn spawn(cfg: DetectConfig, stop: Arc<AtomicBool>, on_change: OnChange) -> Vec<JoinHandle<()>> {
    DongleKind::ALL
        .into_iter()
        .map(|kind| {
            let (stop, on_change) = (stop.clone(), on_change.clone());
            std::thread::spawn(move || match kind {
                DongleKind::PsLink => {
                    poller::run(&mut crate::open_hid, &cfg.poll, &stop, &mut |s| on_change(kind, s));
                }
                DongleKind::PsPulse => {
                    pulse::run(&mut crate::open_pulse, &cfg.pulse, &stop, &mut |s| on_change(kind, s));
                }
            })
        })
        .collect()
}
