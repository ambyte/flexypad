//! Explorer integration for fresh Velopack installations. Portable builds do not run install hooks.

use std::ffi::OsString;

use widestring::U16CString;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};

const KEY: &str = r"Software\Classes\*\shell\FlexyPad.Velopack";

pub(super) fn register() {
    if !installed() {
        return;
    }
    if let Err(error) = register_values() {
        eprintln!("FlexyPad Explorer integration: {error}");
    }
}

fn register_values() -> anyhow::Result<()> {
    let executable = std::env::current_exe()?;
    crate::i18n::apply(crate::settings::Settings::load().ui_language);
    let mut icon = OsString::from("\"");
    icon.push(&executable);
    icon.push("\",0");
    let mut command = OsString::from("\"");
    command.push(&executable);
    command.push("\" -- \"%1\"");
    set_value(KEY, "MUIVerb", crate::i18n::tr("help.explorer_open").into())?;
    set_value(KEY, "Icon", icon)?;
    set_value(&format!(r"{KEY}\command"), "", command)?;
    Ok(())
}

fn set_value(key: &str, name: &str, value: OsString) -> anyhow::Result<()> {
    let key = U16CString::from_str(key)?;
    let name = U16CString::from_str(name)?;
    let value = U16CString::from_os_str(value)?;
    // The UTF-16 strings are NUL-terminated and remain alive for the call.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            std::mem::size_of_val(value.as_slice_with_nul()) as u32,
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32).into());
    }
    Ok(())
}

pub(super) fn unregister() {
    if !installed() {
        return;
    }
    let key = U16CString::from_str(KEY).expect("valid registry key");
    // Only the registration belonging to the Velopack installer is removed.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
}

fn installed() -> bool {
    velopack::UpdateManager::new(velopack::sources::NoneSource {}, None, None)
        .is_ok_and(|manager| !manager.get_is_portable())
}
