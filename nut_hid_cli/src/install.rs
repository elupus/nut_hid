use std::path::{Path, PathBuf};
use std::{env, fs, io};

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIINSTALLDRIVER_FLAGS, DIUNINSTALLDRIVER_FLAGS, DiInstallDriverW, DiUninstallDriverW,
    SP_COPY_STYLE, SPOST_NONE, SetupCopyOEMInfW,
};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, MAX_PATH};
use windows::Win32::System::EventLog::{
    EVENTLOG_ERROR_TYPE, EVENTLOG_INFORMATION_TYPE, EVENTLOG_WARNING_TYPE,
};
use windows::core::{BOOL, HSTRING, PCWSTR, Result};
use windows_registry::LOCAL_MACHINE;

use crate::constants::{EVENT_MESSAGE_FILE, EVENT_SOURCE_KEY, HARDWARE_ID};

const INF_NAME: &str = "nut_hid_driver.inf";

fn default_inf() -> io::Result<PathBuf> {
    Ok(env::current_exe()?.with_file_name(INF_NAME))
}

/// Published names (oem*.inf) of all installed versions of our driver
pub fn installed_drivers() -> io::Result<Vec<PathBuf>> {
    let root = env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let hardware_id = HARDWARE_ID.to_lowercase();

    let mut drivers = Vec::new();
    for entry in fs::read_dir(Path::new(&root).join("INF"))? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.to_lowercase();
        if !name.starts_with("oem") || !name.ends_with(".inf") {
            continue;
        }
        let content = fs::read(&path)?;
        if String::from_utf8_lossy(&content)
            .to_lowercase()
            .contains(&hardware_id)
        {
            drivers.push(path);
        }
    }
    Ok(drivers)
}

fn add_to_driver_store(inf: &HSTRING) -> Result<PathBuf> {
    let mut published = [0u16; MAX_PATH as usize];
    unsafe {
        SetupCopyOEMInfW(
            inf,
            PCWSTR::null(),
            SPOST_NONE,
            SP_COPY_STYLE(0),
            Some(&mut published),
            None,
            None,
        )?;
    }
    let len = published.iter().position(|c| *c == 0).unwrap_or(0);
    Ok(String::from_utf16_lossy(&published[..len]).into())
}

fn uninstall_driver(path: &Path) -> Result<bool> {
    println!("Removing driver {}", path.display());
    let mut need_reboot = BOOL::default();
    unsafe {
        DiUninstallDriverW(
            None,
            &HSTRING::from(path.as_os_str()),
            DIUNINSTALLDRIVER_FLAGS(0),
            Some(&mut need_reboot),
        )?;
    }
    Ok(need_reboot.as_bool())
}

fn register_event_source() -> Result<()> {
    let types = EVENTLOG_ERROR_TYPE.0 | EVENTLOG_WARNING_TYPE.0 | EVENTLOG_INFORMATION_TYPE.0;
    let key = LOCAL_MACHINE.create(EVENT_SOURCE_KEY)?;
    key.set_expand_string("EventMessageFile", EVENT_MESSAGE_FILE)?;
    key.set_u32("TypesSupported", types.into())
}

fn unregister_event_source() -> Result<()> {
    match LOCAL_MACHINE.remove_tree(EVENT_SOURCE_KEY) {
        Err(err) if err.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(()),
        result => result,
    }
}

fn print_result(message: &str, need_reboot: bool) {
    if need_reboot {
        println!("{message}, reboot required to complete");
    } else {
        println!("{message}");
    }
}

pub fn install(inf: Option<PathBuf>) -> Result<()> {
    let inf = std::path::absolute(inf.map_or_else(default_inf, Ok)?)?;
    println!("Installing driver {}", inf.display());

    let inf = HSTRING::from(inf.as_os_str());
    let published = add_to_driver_store(&inf)?;
    println!("Driver published as {}", published.display());
    register_event_source()?;

    let mut need_reboot = BOOL::default();
    match unsafe { DiInstallDriverW(None, &inf, DIINSTALLDRIVER_FLAGS(0), Some(&mut need_reboot)) }
    {
        Err(err) if err.code() == ERROR_NO_MORE_ITEMS.to_hresult() => {
            println!("No device needed updating");
        }
        result => result?,
    }

    let is_published = |driver: &PathBuf| {
        driver
            .as_os_str()
            .eq_ignore_ascii_case(published.as_os_str())
    };
    let (current, other): (Vec<_>, Vec<_>) =
        installed_drivers()?.into_iter().partition(is_published);

    let mut need_reboot = need_reboot.as_bool();
    if current.is_empty() {
        println!("Installed driver not found, keeping other versions");
    } else {
        for driver in other {
            need_reboot |= uninstall_driver(&driver)?;
        }
    }

    print_result("Driver installed", need_reboot);
    Ok(())
}

pub fn uninstall() -> Result<()> {
    unregister_event_source()?;

    let drivers = installed_drivers()?;
    if drivers.is_empty() {
        println!("No driver to remove");
        return Ok(());
    }

    let mut need_reboot = false;
    for driver in drivers {
        need_reboot |= uninstall_driver(&driver)?;
    }

    print_result("Driver removed", need_reboot);
    Ok(())
}
