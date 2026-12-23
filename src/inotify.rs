//! What the watchers of files need of `inotify`.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub fn add_watch(fd: i32, path: &Path, mask: u32) -> i32 {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return -1;
    };
    unsafe { libc::inotify_add_watch(fd, c.as_ptr(), mask) }
}

pub fn rm_watch(fd: i32, wd: i32) {
    if wd >= 0 {
        unsafe {
            libc::inotify_rm_watch(fd, wd);
        }
    }
}

/// Reads all complete `inotify_event` records from `buf[..n]`, yielding `(wd, name)`.
pub fn parse_inotify_events(buf: &[u8]) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let hdr_size = std::mem::size_of::<libc::inotify_event>();
    let mut offset = 0;
    while offset + hdr_size <= buf.len() {
        let mut ev = std::mem::MaybeUninit::<libc::inotify_event>::uninit();
        unsafe {
            std::ptr::copy_nonoverlapping(
                buf.as_ptr().add(offset),
                ev.as_mut_ptr().cast::<u8>(),
                hdr_size,
            );
        }
        let ev = unsafe { ev.assume_init() };
        let name_start = offset + hdr_size;
        let name_end = name_start + ev.len as usize;
        if name_end > buf.len() {
            break;
        }
        let raw_name = &buf[name_start..name_end];
        let nul = raw_name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(raw_name.len());
        let name = String::from_utf8_lossy(&raw_name[..nul]).into_owned();
        out.push((ev.wd, name));
        offset = name_end;
    }
    out
}
