use crate::headset::HeadsetState;

/// Everything the main loop reacts to.
#[derive(Debug, Clone)]
pub enum Event {
    /// Debounced headset state from the poller.
    Headset(HeadsetState),
    /// Windows changed the default output device.
    #[cfg_attr(not(windows), allow(dead_code))]
    DefaultChanged,
    /// An output device was added, removed or changed state.
    #[cfg_attr(not(windows), allow(dead_code))]
    DevicesChanged,
}
