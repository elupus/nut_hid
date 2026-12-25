use windows::core::GUID;
use windows_strings::{PCWSTR, w};

/* 53c0d411-cfb1-4d29-8f81-e705f3ac17a1 */
pub const DEVPROP_NUTHID_GUID: GUID = GUID {
    data1: 0x53c0d411,
    data2: 0xcfb1,
    data3: 0x4d29,
    data4: [0x8f, 0x81, 0xe7, 0x05, 0xf3, 0xac, 0x17, 0xa1],
};

pub const DEVPROP_NUTHID_KEY_HOST: u32 = 2;
pub const DEVPROP_NUTHID_KEY_PORT: u32 = 3;
pub const DEVPROP_NUTHID_KEY_BACKEND: u32 = 4;
pub const DEVPROP_NUTHID_KEY_USERNAME: u32 = 5;
/// Names of the device, saved by the driver
pub const DEVPROP_NUTHID_KEY_MANUFACTURER: u32 = 6;
pub const DEVPROP_NUTHID_KEY_PRODUCT: u32 = 7;
pub const DEVPROP_NUTHID_KEY_SERIAL_NUMBER: u32 = 8;

pub const ENUMERATOR_NAME: PCWSTR = w!("NutHidEnumerator");
pub const HARDWARE_ID: &str = "root\\NutHidDevice";
pub const HARDWARE_IDS: PCWSTR = w!("root\\NutHidDevice\0");
pub const INSTANCE_ID: PCWSTR = w!("NutHidInstance");
pub const TEMPORARY_INSTANCE_ID: PCWSTR = w!("SWD\\NutHidEnumerator\\NutHidInstance");
pub const PERMANENT_INSTANCE_ID: PCWSTR = w!("ROOT\\NutHidDevice\\0000");
pub const DEVICE_DESCRIPTION: PCWSTR = w!("NUT Hid Device");
pub const PARENT_DEVICE_INSTANCE: PCWSTR = w!("HTREE\\ROOT\\0");

pub const EVENT_SOURCE_KEY: &str =
    "SYSTEM\\CurrentControlSet\\Services\\EventLog\\Application\\NutHid";
/// Comes with windows and has generic messages that show the text as is
pub const EVENT_MESSAGE_FILE: &str = "%SystemRoot%\\System32\\EventCreate.exe";

/// The password is not a device property, since all users can read those
pub const PASSWORD_KEY: &str = "SOFTWARE\\NutHid";
pub const PASSWORD_VALUE: &str = "Password";
