//! "Start with Windows": a shortcut in the user's Startup folder. No registry; the user can see
//! and delete it by hand. The shortcut points at the exe where it is now, so moving the exe
//! afterwards breaks it (turn the option off and on again).

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use windows::core::{Interface, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{FOLDERID_Startup, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};

const LINK_NAME: &str = "headset-aware-audio-switcher.lnk";

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

fn startup_folder() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

pub fn shortcut_path() -> Option<PathBuf> {
    startup_folder().map(|d| d.join(LINK_NAME))
}

pub fn is_enabled() -> bool {
    shortcut_path().is_some_and(|p| p.exists())
}

/// Create or remove the shortcut.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let path = shortcut_path().ok_or("cannot find the Startup folder")?;
    if !enabled {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
        };
    }
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate the program: {e}"))?;
    let dir = exe.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    unsafe {
        // Already initialised by the window library in normal use; harmless if so.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.to_string())?;
        let (exe_w, dir_w, path_w) = (wide(exe.as_os_str()), wide(dir.as_os_str()), wide(path.as_os_str()));
        let args: Vec<u16> = "--minimized".encode_utf16().chain(std::iter::once(0)).collect();
        let desc: Vec<u16> = "Headset-aware audio switcher".encode_utf16().chain(std::iter::once(0)).collect();
        link.SetPath(PCWSTR(exe_w.as_ptr())).map_err(|e| e.to_string())?;
        link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr())).map_err(|e| e.to_string())?;
        link.SetArguments(PCWSTR(args.as_ptr())).map_err(|e| e.to_string())?;
        link.SetDescription(PCWSTR(desc.as_ptr())).map_err(|e| e.to_string())?;
        let file: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        file.Save(PCWSTR(path_w.as_ptr()), true).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(())
}
