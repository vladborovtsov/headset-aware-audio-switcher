//! Finds the composite USB device behind a device interface or instance id (Windows only).
//!
//! A dongle that has audio and HID is one USB device with several interfaces (`&MI_00`, `&MI_03`,
//! ...); Windows makes each interface a child device of the whole USB device. The audio output and
//! the HID collection of one dongle therefore share that parent, whichever way the program arrives
//! at it, which is how an output is matched with its own dongle even when two dongles of the same
//! model are plugged in. The key is the parent's instance id (it contains the USB serial number, so
//! it is only shown shortened, see [`crate::dongle::unit_tag`]).

use crate::dongle::{instance_id, is_composite_usb_id};
use std::iter::once;
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_IDW, CM_Get_Parent, CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};

/// How many levels up the search goes (interface device -> USB interface -> USB device is two).
const MAX_LEVELS: usize = 6;

/// The key of the whole USB device that the device interface path or instance id `path` belongs to.
/// `None` when it cannot be worked out (not a USB device, or the device tree cannot be read).
pub fn composite_unit(path: &str) -> Option<String> {
    let mut id = instance_id(path)?;
    for _ in 0..MAX_LEVELS {
        if is_composite_usb_id(&id) {
            return Some(id);
        }
        id = parent_of(&id)?;
    }
    None
}

/// The instance id of the parent of the device with instance id `id`.
fn parent_of(id: &str) -> Option<String> {
    let wide: Vec<u16> = id.encode_utf16().chain(once(0)).collect();
    let (mut node, mut parent) = (0u32, 0u32);
    let mut buf = [0u16; 512];
    // SAFETY: `wide` is NUL-terminated and outlives the call, the out-parameters are valid, and the
    // buffer length is passed as the slice length.
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS {
            return None;
        }
        if CM_Get_Device_IDW(parent, &mut buf, 0) != CR_SUCCESS {
            return None;
        }
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]).to_uppercase())
}
