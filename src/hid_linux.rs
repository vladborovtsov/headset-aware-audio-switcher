//! Linux `hidraw` feature-report source.
//!
//! Not the product (the target is Windows) — it lets the detection be exercised against real
//! hardware from a Linux machine. Needs read/write access to `/dev/hidrawN` (usually root).

use crate::headset::{FeatureSource, PID, VID};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;

pub struct HidrawSource {
    file: File,
}

/// Find the adapter's hidraw node via sysfs and open it.
pub fn open() -> io::Result<Box<dyn FeatureSource>> {
    let want = format!("HID_ID=0003:{:08X}:{:08X}", VID, PID);
    for entry in fs::read_dir("/sys/class/hidraw")? {
        let entry = entry?;
        let uevent = fs::read_to_string(entry.path().join("device/uevent")).unwrap_or_default();
        if uevent.lines().any(|l| l.eq_ignore_ascii_case(&want)) {
            let node = format!("/dev/{}", entry.file_name().to_string_lossy());
            let file = OpenOptions::new().read(true).write(true).open(node)?;
            return Ok(Box::new(HidrawSource { file }));
        }
    }
    Err(io::Error::new(io::ErrorKind::NotFound, "PlayStation Link adapter not found"))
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
