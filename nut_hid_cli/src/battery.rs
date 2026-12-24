use windows::Win32::Foundation::{HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::System::Power::{PowerGetActiveScheme, PowerReadDCValueIndex};
use windows::Win32::System::SystemServices::{
    GUID_BATTERY_DISCHARGE_ACTION_0, GUID_BATTERY_DISCHARGE_ACTION_1,
    GUID_BATTERY_DISCHARGE_LEVEL_0, GUID_BATTERY_DISCHARGE_LEVEL_1, GUID_BATTERY_SUBGROUP,
};
use windows::core::{GUID, Result};

use crate::status::print_field;

const DO_NOTHING: u32 = 0;
const SLEEP: u32 = 1;
const HIBERNATE: u32 = 2;
const SHUT_DOWN: u32 = 3;

fn read_setting(setting: &GUID) -> Result<u32> {
    let mut scheme = std::ptr::null_mut();
    let mut value = 0;
    unsafe {
        PowerGetActiveScheme(None, &mut scheme).ok()?;
        let result = PowerReadDCValueIndex(
            None,
            Some(scheme),
            Some(&GUID_BATTERY_SUBGROUP),
            Some(setting),
            &mut value,
        );
        LocalFree(Some(HLOCAL(scheme.cast())));
        WIN32_ERROR(result).ok()?;
    }
    Ok(value)
}

fn describe_action(action: u32) -> String {
    match action {
        DO_NOTHING => "do nothing".into(),
        SLEEP => "sleep".into(),
        HIBERNATE => "hibernate".into(),
        SHUT_DOWN => "shut down".into(),
        _ => format!("unknown action {action}"),
    }
}

pub fn print_settings() {
    for (name, level, action) in [
        (
            "Critical",
            GUID_BATTERY_DISCHARGE_LEVEL_0,
            GUID_BATTERY_DISCHARGE_ACTION_0,
        ),
        (
            "Low",
            GUID_BATTERY_DISCHARGE_LEVEL_1,
            GUID_BATTERY_DISCHARGE_ACTION_1,
        ),
    ] {
        let level =
            read_setting(&level).map_or_else(|err| err.to_string(), |level| format!("{level}%"));
        let action = read_setting(&action).map_or_else(|err| err.to_string(), describe_action);
        print_field(name, &format!("{action} at {level}"));
    }
}

/// Windows decides what happens on a critical battery, so the driver can't shut down by itself
pub fn warn_if_not_shutting_down() {
    let Ok(action @ (DO_NOTHING | SLEEP)) = read_setting(&GUID_BATTERY_DISCHARGE_ACTION_0) else {
        return;
    };
    println!(
        "\nWarning: Windows is set to {} when the battery is critical, so this computer\n\
         won't shut down before the UPS is empty. To shut down instead, run as administrator:\n  \
         powercfg /setdcvalueindex SCHEME_CURRENT SUB_BATTERY BATACTIONCRIT {SHUT_DOWN}\n  \
         powercfg /setactive SCHEME_CURRENT",
        describe_action(action)
    );
}
