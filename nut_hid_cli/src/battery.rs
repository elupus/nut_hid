use std::ffi::c_void;
use std::fs::File;
use std::os::windows::io::AsRawHandle;

use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree, WIN32_ERROR};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{
    BATTERY_INFORMATION, BATTERY_MANUFACTURE_DATE, BATTERY_QUERY_INFORMATION,
    BATTERY_QUERY_INFORMATION_LEVEL, BATTERY_STATUS, BATTERY_WAIT_STATUS, BatteryDeviceName,
    BatteryInformation, BatteryManufactureDate, BatteryManufactureName,
    IOCTL_BATTERY_QUERY_INFORMATION, IOCTL_BATTERY_QUERY_STATUS, IOCTL_BATTERY_QUERY_TAG,
    PowerGetActiveScheme, PowerReadDCValueIndex,
};
use windows::Win32::System::SystemServices::{
    GUID_BATTERY_DISCHARGE_ACTION_0, GUID_BATTERY_DISCHARGE_ACTION_1,
    GUID_BATTERY_DISCHARGE_LEVEL_0, GUID_BATTERY_DISCHARGE_LEVEL_1, GUID_BATTERY_SUBGROUP,
};
use windows::core::{GUID, Result};

use crate::status::{from_wide, print_field};

const DO_NOTHING: u32 = 0;
const SLEEP: u32 = 1;
const HIBERNATE: u32 = 2;
const SHUT_DOWN: u32 = 3;

/// The battery as the windows battery driver sees it
struct Battery {
    file: File,
    tag: u32,
}

impl Battery {
    fn open(file: File) -> Option<Self> {
        let mut battery = Self { file, tag: 0 };
        let timeout = 0u32;
        battery.tag = battery.control(IOCTL_BATTERY_QUERY_TAG, &timeout)?;
        Some(battery)
    }

    /// The types must match what windows documents for the code
    fn control<I, O: Default>(&self, code: u32, input: &I) -> Option<O> {
        let mut output = O::default();
        let mut len = 0;
        unsafe {
            DeviceIoControl(
                HANDLE(self.file.as_raw_handle()),
                code,
                Some(std::ptr::from_ref(input).cast()),
                size_of::<I>() as u32,
                Some(std::ptr::from_mut(&mut output).cast::<c_void>()),
                size_of::<O>() as u32,
                Some(&mut len),
                None,
            )
        }
        .ok()?;
        Some(output)
    }

    fn query<O: Default>(&self, level: BATTERY_QUERY_INFORMATION_LEVEL) -> Option<O> {
        let input = BATTERY_QUERY_INFORMATION {
            BatteryTag: self.tag,
            InformationLevel: level,
            ..Default::default()
        };
        self.control(IOCTL_BATTERY_QUERY_INFORMATION, &input)
    }

    fn text(&self, level: BATTERY_QUERY_INFORMATION_LEVEL) -> Option<String> {
        let text = self.query::<Text>(level)?;
        Some(from_wide(&text.0)).filter(|text| !text.is_empty())
    }

    /// In millivolts
    fn voltage(&self) -> Option<u32> {
        let input = BATTERY_WAIT_STATUS {
            BatteryTag: self.tag,
            ..Default::default()
        };
        let status: BATTERY_STATUS = self.control(IOCTL_BATTERY_QUERY_STATUS, &input)?;
        Some(status.Voltage).filter(|voltage| !matches!(*voltage, 0 | u32::MAX))
    }
}

struct Text([u16; 128]);

impl Default for Text {
    fn default() -> Self {
        Self([0; 128])
    }
}

/// Windows only reads these when the device starts, so they can differ from what the UPS reports.
/// Returns the manufacturer and model
pub fn print_details(file: File) -> Option<[Option<String>; 2]> {
    let battery = Battery::open(file)?;

    let names = [BatteryManufactureName, BatteryDeviceName].map(|level| battery.text(level));
    print_list("Model", names.clone(), " ");

    let information: BATTERY_INFORMATION = battery.query(BatteryInformation).unwrap_or_default();
    let chemistry = String::from_utf8_lossy(&information.Chemistry)
        .trim_end_matches('\0')
        .to_string();
    let date = battery
        .query::<BATTERY_MANUFACTURE_DATE>(BatteryManufactureDate)
        .filter(|date| date.Month != 0);
    print_list(
        "Type",
        [
            Some(chemistry).filter(|chemistry| !chemistry.is_empty()),
            battery
                .voltage()
                .map(|voltage| format!("{} V", f64::from(voltage) / 1000.0)),
            date.map(|date| format!("made {}-{:02}-{:02}", date.Year, date.Month, date.Day)),
        ],
        ", ",
    );

    let level = |name, value| (value != 0).then(|| format!("{name} at {value}%"));
    print_list(
        "Levels",
        [
            level("low", information.DefaultAlert1),
            level("warning", information.DefaultAlert2),
        ],
        ", ",
    );
    Some(names)
}

fn print_list<const N: usize>(name: &str, values: [Option<String>; N], separator: &str) {
    let values: Vec<_> = values.into_iter().flatten().collect();
    if !values.is_empty() {
        print_field(name, &values.join(separator));
    }
}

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
