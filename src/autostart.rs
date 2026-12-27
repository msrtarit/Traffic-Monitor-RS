//! Starting with Windows, through the current user's `Run` list.

use crate::win::wide;
use std::{io, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::ERROR_FILE_NOT_FOUND,
    System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
        RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
    },
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager records entries the user has switched off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "TrafficMonitorRs";

fn check(status: u32) -> io::Result<()> {
    match status {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn delete(key: &str) -> io::Result<()> {
    let status =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(NAME).as_ptr()) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(status)
}

pub fn is_enabled() -> bool {
    let registered = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            null_mut(),
        ) == 0
    };
    let mut state = [0u8; 12];
    let mut size = state.len() as u32;
    let known = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(APPROVED).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            state.as_mut_ptr().cast(),
            &mut size,
        ) == 0
    };
    // An odd first byte means "disabled in Task Manager".
    registered && !(known && state[0] & 1 == 1)
}

/// Adds or removes the entry for this copy of the program.
pub fn set(enabled: bool) -> io::Result<()> {
    if !enabled {
        return delete(RUN);
    }
    let exe = std::env::current_exe()?;
    let command = wide(&format!("\"{}\"", exe.display()));
    check(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(RUN).as_ptr(),
            wide(NAME).as_ptr(),
            REG_SZ,
            command.as_ptr().cast(),
            (command.len() * 2) as u32,
        )
    })?;
    delete(APPROVED)
}
