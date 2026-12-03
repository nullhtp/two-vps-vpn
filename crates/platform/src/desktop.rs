use anyhow::Result;
use std::{ffi::OsStr, path::Path};

pub fn open(path: &Path) -> Result<()> {
    open_target(path.as_os_str(), &path.display().to_string())
}

pub fn open_url(url: &str) -> Result<()> {
    anyhow::ensure!(
        (url.starts_with("http://") || url.starts_with("https://")) && !url.contains('\0'),
        "Unsupported URL: {url}"
    );
    open_target(OsStr::new(url), url)
}

#[cfg(windows)]
fn to_wide(value: &OsStr) -> Result<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = value.encode_wide().collect();
    anyhow::ensure!(!wide.contains(&0), "Target contains interior NUL byte");
    wide.push(0);
    Ok(wide)
}

#[cfg(windows)]
fn open_target(target: &OsStr, label: &str) -> Result<()> {
    use std::{ffi::c_void, ptr};

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const SW_SHOWNORMAL: i32 = 1;

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }

    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> *mut c_void;
    }

    let operation = to_wide(OsStr::new("open"))?;
    let file = to_wide(target)?;

    // SAFETY: `operation` and `file` are NUL-terminated UTF-16 buffers that stay alive
    // for the duration of `ShellExecuteW`; optional pointers are null. `CoUninitialize`
    // is only called when `CoInitializeEx` succeeded (`hr >= 0`).
    let status = unsafe {
        let hr = CoInitializeEx(
            ptr::null_mut(),
            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
        );
        let result = ShellExecuteW(
            ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
        if hr >= 0 {
            CoUninitialize();
        }
        result as isize
    };

    anyhow::ensure!(
        status > 32,
        "Could not open {label} (ShellExecuteW returned {status})"
    );
    Ok(())
}

#[cfg(not(windows))]
fn open_target(target: &OsStr, label: &str) -> Result<()> {
    use std::process::Command;

    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    anyhow::ensure!(
        Command::new(program).arg(target).status()?.success(),
        "Could not open {label}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_url_rejects_non_http_and_nul_urls() {
        for invalid in [
            "",
            "file:///tmp/test",
            "javascript:alert(1)",
            "C:\\Windows",
            "http://127.0.0.1:8080/auth?token=a\0b",
        ] {
            assert!(open_url(invalid).is_err(), "expected error for {invalid:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn to_wide_terminates_urls_and_rejects_interior_nul() {
        let url = "http://127.0.0.1:8080/auth?token=abc123";
        let wide = to_wide(OsStr::new(url)).unwrap();
        assert_eq!(wide.last(), Some(&0));
        assert!(to_wide(OsStr::new("http://127.0.0.1/a\0b")).is_err());
    }
}
