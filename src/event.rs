use crate::dongle::DongleKind;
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
    /// A dongle's debounced headset state.
    Headset(DongleKind, HeadsetState),
    /// Windows changed the default output device.
    DefaultChanged,
    /// An output device was added, removed or changed state.
    DevicesChanged,
    /// Something the user asked for in the GUI.
    Command(Command),
}
