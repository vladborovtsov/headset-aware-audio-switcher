//! Linux `hidraw` feature-report source.
//!
//! Not the product (the target is Windows) — it lets the detection be exercised against real
//! hardware from a Linux machine. Needs read/write access to `/dev/hidrawN` (usually root).

use crate::dongle::DongleKind;
use crate::headset::FeatureSource;
use crate::input::ReportSource;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::time::Duration;

pub struct HidrawSource {
    file: File,
}

/// Every hidraw node of a dongle model as `(unit, node)`, found through sysfs. The unit names the
/// physical USB device (its place in `/sys/bus/usb/devices`, e.g. `1-3.2`), so two dongles of the
/// same model can be told apart; it stays the same while the dongle stays in the same port.
fn nodes(kind: DongleKind) -> Vec<(String, String)> {
    let (vid, pid) = kind.vid_pid();
    let want = format!("HID_ID=0003:{vid:08X}:{pid:08X}");
    let Ok(dir) = fs::read_dir("/sys/class/hidraw") else { return Vec::new() };
    let mut found = Vec::new();
    for entry in dir.flatten() {
        let uevent = fs::read_to_string(entry.path().join("device/uevent")).unwrap_or_default();
        if !uevent.lines().any(|l| l.eq_ignore_ascii_case(&want)) {
            continue;
        }
        // .../<usb device>/<usb device>:<config>.<interface>/<hid device>
        let unit = fs::canonicalize(entry.path().join("device"))
            .ok()
            .and_then(|p| p.parent()?.parent()?.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned());
        found.push((unit, format!("/dev/{}", entry.file_name().to_string_lossy())));
    }
    found.sort();
    found
}

fn not_found(kind: DongleKind) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{} not found", kind.label()))
}

/// The `/dev/hidrawN` node of the first dongle of a model.
fn find_node(kind: DongleKind) -> io::Result<String> {
    nodes(kind).into_iter().next().map(|(_, node)| node).ok_or_else(|| not_found(kind))
}

/// The dongles of a model that are plugged in right now, one entry per physical unit.
pub fn input_units(kind: DongleKind) -> Vec<String> {
    nodes(kind).into_iter().map(|(unit, _)| unit).collect()
}

/// Find the PlayStation Link adapter's hidraw node and open it.
pub fn open() -> io::Result<Box<dyn FeatureSource>> {
    let file = OpenOptions::new().read(true).write(true).open(find_node(DongleKind::PsLink)?)?;
    Ok(Box::new(HidrawSource { file }))
}

/// Find a dongle's hidraw node and open it for reading input reports. Nothing is ever written
/// to it.
pub fn open_input(kind: DongleKind) -> io::Result<Box<dyn ReportSource>> {
    let file = OpenOptions::new().read(true).open(find_node(kind)?)?;
    Ok(Box::new(HidrawReader { file }))
}

/// Same, for one named unit from [`input_units`].
pub fn open_input_unit(kind: DongleKind, unit: &str) -> io::Result<Box<dyn ReportSource>> {
    let (_, node) = nodes(kind).into_iter().find(|(u, _)| u == unit).ok_or_else(|| not_found(kind))?;
    let file = OpenOptions::new().read(true).open(node)?;
    Ok(Box::new(HidrawReader { file }))
}

pub struct HidrawReader {
    file: File,
}

impl ReportSource for HidrawReader {
    fn read(&mut self, timeout: Duration) -> io::Result<Option<Vec<u8>>> {
        let mut pfd = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
        // SAFETY: `pfd` is a valid pollfd and we pass a count of one.
        let n = unsafe { libc::poll(&mut pfd, 1, ms) };
        if n < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted { Ok(None) } else { Err(e) };
        }
        if n == 0 {
            return Ok(None);
        }
        if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "dongle removed"));
        }
        let mut buf = [0u8; 256];
        let n = self.file.read(&mut buf)?;
        Ok(Some(buf[..n].to_vec()))
    }
}

/// `HIDIOCGFEATURE(len)` = `_IOC(_IOC_READ | _IOC_WRITE, 'H', 0x07, len)`.
fn hidiocgfeature(len: usize) -> libc::c_ulong {
    ((3u64 << 30) | ((len as u64) << 16) | ((b'H' as u64) << 8) | 0x07) as libc::c_ulong
}

impl FeatureSource for HidrawSource {
    fn get_feature(&mut self, report_id: u8) -> io::Result<Vec<u8>> {
        let mut buf = vec![0u8; 256];
        buf[0] = report_id;
        // SAFETY: the fd is valid for the lifetime of `self.file`, and `buf` is 256 bytes,
        // which is the length encoded in the request.
        let n = unsafe { libc::ioctl(self.file.as_raw_fd(), hidiocgfeature(buf.len()) as _, buf.as_mut_ptr()) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(n as usize);
        Ok(buf)
    }
}
