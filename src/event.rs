use crate::dongle::{DongleId, DongleKind};
use crate::headset::HeadsetState;

/// A request from the user interface to the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// "Return to this output when no headset is connected" (an output device id).
    SetReturnDevice(String),
    /// Stop (true) or resume (false) changing the default output. Tracking continues.
    Pause(bool),
    /// Stop the engine.
    Quit,
}

/// Everything the main loop reacts to.
#[derive(Debug, Clone)]
pub enum Event {
    /// A model's debounced headset state, for the status and the log (several dongles of one model
    /// are merged into one state).
    Headset(DongleKind, HeadsetState),
    /// One dongle's headset state: whether a headset is connected to it. This is what the switching
    /// follows (a dongle that went away counts as "not connected").
    Unit(DongleId, bool),
    /// Windows changed the default output device.
    DefaultChanged,
    /// An output device was added, removed or changed state.
    DevicesChanged,
    /// Something the user asked for in the GUI.
    Command(Command),
}
