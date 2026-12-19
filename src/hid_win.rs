//! Windows HID feature-report source, built on the `hidapi` crate (native Windows backend).
//!
//! The adapter's HID interface has several top-level collections, which Windows exposes as
//! separate device paths. The feature reports we need are expected in the vendor collection
//! (usage page 0xFF01), but rather than rely on that this opens each `054c:0ecc` path in turn
//! and keeps the first one that answers report 0x82.

use crate::headset::{FeatureSource, PID, REPORT_STATE, VID};
use hidapi::{HidApi, HidDevice};
use std::io;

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
