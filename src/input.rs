//! Dongles that push HID input reports (rather than being polled) are listened to here.
//!
//! The loop is the same for every such dongle: open the device, wait for reports, hand them to a
//! [`Decoder`] that knows the dongle's report format and turns them into [`HeadsetState`]s, and
//! start over when the dongle disappears. Only the decoder differs (`pulse.rs`, `pdp.rs`).

use crate::headset::HeadsetState;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Anything that delivers a dongle's input reports (report id first).
pub trait ReportSource {
    /// Wait up to `timeout` for one report. `Ok(None)` means nothing arrived in time; an error
    /// means the dongle is gone.
    fn read(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>>;
}

/// Opens (or re-opens) a dongle's HID interface.
pub type Opener<'a> = dyn FnMut() -> io::Result<Box<dyn ReportSource>> + 'a;

/// Knows one dongle's report format.
pub trait Decoder {
    /// A report arrived. Returns a state when the connected/not-connected decision changed.
    fn on_report(&mut self, raw: &[u8], now: Instant) -> Option<HeadsetState>;
    /// Called regularly, also when nothing arrived (for decisions that wait out a time).
    fn on_tick(&mut self, _now: Instant) -> Option<HeadsetState> {
        None
    }
    /// How long the loop may wait for the next report before it must call [`Decoder::on_tick`].
    fn next_wait(&self, _now: Instant, at_most: Duration) -> Duration {
        at_most
    }
    /// Forget everything (the dongle was unplugged or re-opened).
    fn reset(&mut self);
}

/// How often a closed dongle is looked for again.
const REOPEN_EVERY: Duration = Duration::from_secs(1);
/// Longest single wait, so `stop` is noticed promptly.
const MAX_WAIT: Duration = Duration::from_millis(250);

/// Listen until `stop` is set, calling `on_change` whenever the reported state changes. A dongle
/// that cannot be opened or read is reported as [`HeadsetState::unreadable`] and looked for again.
/// A freshly opened one is "waiting" until the decoder has decided something.
pub fn run(open: &mut Opener<'_>, decoder: &mut dyn Decoder, stop: &AtomicBool, on_change: &mut dyn FnMut(&HeadsetState)) {
    let mut source: Option<Box<dyn ReportSource>> = None;
    let mut last: Option<HeadsetState> = None;
    let mut report = |state: HeadsetState, on_change: &mut dyn FnMut(&HeadsetState)| {
        if last.as_ref() != Some(&state) {
            last = Some(state.clone());
            on_change(&state);
        }
    };
    while !stop.load(Ordering::Relaxed) {
        if source.is_none() {
            match open() {
                Ok(s) => {
                    source = Some(s);
                    decoder.reset();
                    report(HeadsetState::waiting(), on_change);
                }
                Err(_) => {
                    report(HeadsetState::unreadable(), on_change);
                    std::thread::sleep(REOPEN_EVERY);
                    continue;
                }
            }
        }
        let wait = decoder.next_wait(Instant::now(), MAX_WAIT);
        match source.as_mut().expect("opened above").read(wait) {
            Ok(Some(raw)) => {
                if let Some(state) = decoder.on_report(&raw, Instant::now()) {
                    report(state, on_change);
                }
            }
            Ok(None) => {}
            Err(_) => {
                source = None;
                report(HeadsetState::unreadable(), on_change);
                continue;
            }
        }
        if let Some(state) = decoder.on_tick(Instant::now()) {
            report(state, on_change);
        }
    }
}

/// What one model of dongle says when several units of it are plugged in: a headset on any unit
/// counts. Without one, the most informative state wins (decided, then waiting, then unreadable).
/// The switcher only knows models, so this is where the units are folded into one.
pub fn merge<'a>(states: impl IntoIterator<Item = &'a HeadsetState>) -> HeadsetState {
    let all: Vec<&HeadsetState> = states.into_iter().collect();
    all.iter()
        .find(|s| s.connected)
        .or_else(|| all.iter().find(|s| s.readable && s.known))
        .or_else(|| all.iter().find(|s| s.readable))
        .map(|s| (*s).clone())
        .unwrap_or_else(HeadsetState::unreadable)
}

/// How often the list of plugged-in units is looked at.
const RELIST_EVERY: Duration = Duration::from_secs(1);

/// Listen to every unit of a dongle model that is plugged in, and report the merged state (see
/// [`merge`]) whenever it changes. Units that show up later are picked up, units that go away
/// are dropped. `run_one(unit, flag, report)` listens to one unit until `flag` is set, and
/// `on_unit(unit, connected)` is told about every report of a unit (and `false` when it goes away), so
/// that each dongle can be followed on its own. With no unit at all the state is [`HeadsetState::unreadable`].
pub fn run_units(
    list: &(dyn Fn() -> Vec<String> + Sync),
    run_one: &(dyn Fn(&str, &AtomicBool, &mut dyn FnMut(&HeadsetState)) + Sync),
    stop: &AtomicBool,
    on_change: &(dyn Fn(&HeadsetState) + Sync),
    on_unit: &(dyn Fn(&str, bool) + Sync),
) {
    #[derive(Default)]
    struct Shared {
        states: BTreeMap<String, HeadsetState>,
        last: Option<HeadsetState>,
    }
    fn emit(sh: &mut Shared, on_change: &(dyn Fn(&HeadsetState) + Sync)) {
        let mut merged = merge(sh.states.values());
        // With several units, say how many have a headset so that each one's plug/unplug shows up
        // in the log even while the merged "connected" stays the same.
        if sh.states.len() > 1 {
            let with = sh.states.values().filter(|s| s.connected).count();
            merged.detail = format!("{}; headsets on {with} of {} units", merged.detail, sh.states.len());
        }
        if sh.last.as_ref() != Some(&merged) {
            sh.last = Some(merged.clone());
            on_change(&merged);
        }
    }
    let shared = Mutex::new(Shared::default());
    emit(&mut shared.lock().expect("not poisoned"), on_change);
    std::thread::scope(|scope| {
        let mut running: BTreeMap<String, Arc<AtomicBool>> = BTreeMap::new();
        while !stop.load(Ordering::Relaxed) {
            let now: BTreeSet<String> = list().into_iter().collect();
            let gone: Vec<String> = running.keys().filter(|u| !now.contains(*u)).cloned().collect();
            for unit in gone {
                let flag = running.remove(&unit).expect("listed above");
                flag.store(true, Ordering::Relaxed);
                let mut sh = shared.lock().expect("not poisoned");
                sh.states.remove(&unit);
                on_unit(&unit, false);
                emit(&mut sh, on_change);
            }
            for unit in now {
                if running.contains_key(&unit) {
                    continue;
                }
                let flag = Arc::new(AtomicBool::new(false));
                running.insert(unit.clone(), flag.clone());
                let shared = &shared;
                scope.spawn(move || {
                    run_one(&unit, &flag, &mut |state| {
                        let mut sh = shared.lock().expect("not poisoned");
                        // A unit that was dropped meanwhile must not come back through a late report.
                        if flag.load(Ordering::Relaxed) {
                            return;
                        }
                        sh.states.insert(unit.clone(), state.clone());
                        on_unit(&unit, state.connected);
                        emit(&mut sh, on_change);
                    });
                });
            }
            // Sleep in small steps so `stop` is noticed promptly.
            let until = Instant::now() + RELIST_EVERY;
            while Instant::now() < until && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        for flag in running.values() {
            flag.store(true, Ordering::Relaxed);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(connected: bool, known: bool, readable: bool, name: &str) -> HeadsetState {
        HeadsetState { connected, name: name.into(), detail: String::new(), readable, known }
    }

    #[test]
    fn a_headset_on_any_unit_counts() {
        let off = st(false, true, true, "");
        let on = st(true, true, true, "B");
        assert_eq!(merge([&off, &on]), on);
        assert_eq!(merge([&on, &off]), on);
    }

    #[test]
    fn without_a_headset_the_most_informative_state_wins() {
        let (unread, waiting, off) = (HeadsetState::unreadable(), HeadsetState::waiting(), st(false, true, true, ""));
        assert_eq!(merge([&unread, &waiting]), waiting);
        assert_eq!(merge([&waiting, &off, &unread]), off);
        assert_eq!(merge([&unread]), unread);
        assert_eq!(merge(std::iter::empty()), unread, "no unit at all");
    }

    /// Fake listeners: a unit reports "waiting", then whatever the test sets in `script`.
    #[test]
    fn units_come_and_go_and_are_merged() {
        use std::sync::atomic::AtomicUsize;
        let units = Mutex::new(vec!["a".to_string()]);
        // How many headsets are plugged: unit "a" and "b" each read their own flag.
        let plugged = Mutex::new(BTreeMap::<String, bool>::new());
        let log = Mutex::new(Vec::<HeadsetState>::new());
        let per_unit = Mutex::new(Vec::<(String, bool)>::new());
        let stop = AtomicBool::new(false);
        let started = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                run_units(
                    &|| units.lock().unwrap().clone(),
                    &|unit, flag, cb| {
                        started.fetch_add(1, Ordering::Relaxed);
                        let mut last = None;
                        cb(&HeadsetState::waiting());
                        while !flag.load(Ordering::Relaxed) {
                            let now = plugged.lock().unwrap().get(unit).copied().unwrap_or(false);
                            if last != Some(now) {
                                last = Some(now);
                                cb(&st(now, true, true, unit));
                            }
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    },
                    &stop,
                    &|s| log.lock().unwrap().push(s.clone()),
                    &|unit, connected| per_unit.lock().unwrap().push((unit.to_string(), connected)),
                );
            });
            let wait_for = |f: &dyn Fn(&[HeadsetState]) -> bool| {
                for _ in 0..600 {
                    if f(&log.lock().unwrap()) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                panic!("timed out; log = {:?}", log.lock().unwrap());
            };
            wait_for(&|l| l.last().is_some_and(|s| s.known && !s.connected));
            plugged.lock().unwrap().insert("a".into(), true);
            wait_for(&|l| l.last().is_some_and(|s| s.connected && s.name == "a"));
            // A second unit appears (found at the next relist); its headset joins in.
            units.lock().unwrap().push("b".into());
            plugged.lock().unwrap().insert("b".into(), true);
            wait_for(&|l| l.last().is_some_and(|s| s.detail.contains("headsets on 2 of 2 units")));
            plugged.lock().unwrap().insert("a".into(), false);
            wait_for(&|l| l.last().is_some_and(|s| s.connected && s.name == "b" && s.detail.contains("on 1 of 2")));
            // Unit b is unplugged altogether: its headset must stop counting.
            units.lock().unwrap().retain(|u| u != "b");
            wait_for(&|l| l.last().is_some_and(|s| s.known && !s.connected));
            // Nothing left at all.
            units.lock().unwrap().clear();
            wait_for(&|l| l.last().is_some_and(|s| !s.readable));
            stop.store(true, Ordering::Relaxed);
        });
        assert_eq!(started.load(Ordering::Relaxed), 2, "one listener per unit");
        let log = log.into_inner().unwrap();
        assert!(!log[0].readable, "starts with nothing found");
        assert!(log.windows(2).all(|w| w[0] != w[1]), "only changes are reported");
        assert!(log.iter().any(|s| s.detail.contains("headsets on 2 of 2 units")), "both units counted: {log:?}");
        // Every unit is also followed on its own, and a unit that went away ends as "not connected".
        let per_unit = per_unit.into_inner().unwrap();
        assert!(per_unit.contains(&("a".to_string(), true)) && per_unit.contains(&("b".to_string(), true)));
        assert_eq!(per_unit.iter().rev().find(|(u, _)| u == "b"), Some(&("b".to_string(), false)));
    }
}
