//! Windows HID feature-report source, built on the `hidapi` crate (native Windows backend).
//!
//! The adapter's HID interface has several top-level collections, which Windows exposes as
//! separate device paths. The feature reports we need are expected in the vendor collection
//! (usage page 0xFF01), but rather than rely on that this opens each `054c:0ecc` path in turn
//! and keeps the first one that answers report 0x82.

use crate::headset::{FeatureSource, PID, REPORT_STATE, VID};
use crate::dongle::DongleKind;
use crate::input::ReportSource;
use hidapi::{HidApi, HidDevice};
use std::io;
use std::time::Duration;

/// `HidD_GetFeature` insists on a buffer of exactly the collection's feature report length.
/// The largest report in the vendor collection is 64 bytes (id + 63); the others are guesses
/// in case the length differs on a given driver.
const CANDIDATE_LENGTHS: [usize; 4] = [64, 65, 36, 256];

pub struct HidSource {
    api: HidApi,
    dev: Option<(HidDevice, usize)>,
}

pub fn open() -> io::Result<Box<dyn FeatureSource>> {
    let api = HidApi::new().map_err(to_io)?;
    let mut src = HidSource { api, dev: None };
    src.connect()?;
    Ok(Box::new(src))
}

fn to_io(e: hidapi::HidError) -> io::Error {
    io::Error::new(io::ErrorKind::Other, e.to_string())
}

fn probe(dev: &HidDevice) -> Option<usize> {
    for len in CANDIDATE_LENGTHS {
        let mut buf = vec![0u8; len];
        buf[0] = REPORT_STATE;
        if dev.get_feature_report(&mut buf).is_ok() {
            return Some(len);
        }
    }
    None
}

impl HidSource {
    fn connect(&mut self) -> io::Result<()> {
        self.api.refresh_devices().map_err(to_io)?;
        let mut paths: Vec<_> = self
            .api
            .device_list()
            .filter(|d| d.vendor_id() == VID && d.product_id() == PID)
            .collect();
        // Vendor-defined collection first.
        paths.sort_by_key(|d| if d.usage_page() == 0xFF01 { 0 } else { 1 });
        for info in paths {
            if let Ok(dev) = info.open_device(&self.api) {
                if let Some(len) = probe(&dev) {
                    self.dev = Some((dev, len));
                    return Ok(());
                }
            }
        }
        Err(io::Error::new(io::ErrorKind::NotFound, "PlayStation Link adapter HID interface not found"))
    }
}

impl FeatureSource for HidSource {
    fn get_feature(&mut self, report_id: u8) -> io::Result<Vec<u8>> {
        if self.dev.is_none() {
            self.connect()?;
        }
        let (dev, len) = self.dev.as_ref().expect("connected above");
        let mut buf = vec![0u8; *len];
        buf[0] = report_id;
        match dev.get_feature_report(&mut buf) {
            Ok(n) => {
                buf.truncate(n);
                Ok(buf)
            }
            Err(e) => {
                // Only the state report decides whether the handle is still good: if it
                // fails the adapter is unplugged or the handle went stale, so drop it and
                // re-enumerate next time. A refused name report just means "no name".
                if report_id == REPORT_STATE {
                    self.dev = None;
                }
                Err(to_io(e))
            }
        }
    }
}

/// Listens for a dongle's input reports. Windows exposes every top-level HID collection as its own
/// device, so the one that carries the report is picked by usage page (and usage).
pub struct InputSource {
    dev: HidDevice,
}

/// The HID paths of a dongle model's input collection, one per physical unit (Windows gives each
/// unit its own device path, which also tells two dongles of the same model apart).
fn input_paths(api: &HidApi, kind: DongleKind) -> Vec<&hidapi::DeviceInfo> {
    let (vid, pid) = kind.vid_pid();
    let Some((page, usage)) = kind.input_collection() else { return Vec::new() };
    let mut found: Vec<_> = api
        .device_list()
        .filter(|d| {
            d.vendor_id() == vid && d.product_id() == pid && d.usage_page() == page && usage.map_or(true, |u| d.usage() == u)
        })
        .collect();
    found.sort_by(|a, b| a.path().cmp(b.path()));
    found
}

/// The key that ties a unit (a HID path from [`input_units`]) to its audio output: the composite
/// USB device both belong to. `None` when the device tree cannot be read.
pub fn unit_key(unit: &str) -> Option<String> {
    crate::usb_win::composite_unit(unit)
}

/// The dongles of a model that are plugged in right now, one entry per physical unit.
pub fn input_units(kind: DongleKind) -> Vec<String> {
    let Ok(api) = HidApi::new() else { return Vec::new() };
    input_paths(&api, kind).iter().map(|d| d.path().to_string_lossy().into_owned()).collect()
}

fn open_unit(kind: DongleKind, unit: Option<&str>) -> io::Result<Box<dyn ReportSource>> {
    if kind.input_collection().is_none() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("{} has no input reports", kind.label())));
    }
    let api = HidApi::new().map_err(to_io)?;
    let info = input_paths(&api, kind)
        .into_iter()
        .find(|d| unit.map_or(true, |u| d.path().to_string_lossy() == u))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{} HID interface not found", kind.label())))?;
    let dev = info.open_device(&api).map_err(to_io)?;
    Ok(Box::new(InputSource { dev }))
}

/// Open the first dongle of a model.
pub fn open_input(kind: DongleKind) -> io::Result<Box<dyn ReportSource>> {
    open_unit(kind, None)
}

/// Open one named unit from [`input_units`].
pub fn open_input_unit(kind: DongleKind, unit: &str) -> io::Result<Box<dyn ReportSource>> {
    open_unit(kind, Some(unit))
}

impl ReportSource for InputSource {
    fn read(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let mut buf = [0u8; 128];
        let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
        match self.dev.read_timeout(&mut buf, ms) {
            Ok(0) => Ok(None),
            Ok(n) => Ok(Some(buf[..n].to_vec())),
            Err(e) => Err(to_io(e)),
        }
    }
}
