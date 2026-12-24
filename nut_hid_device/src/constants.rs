pub const NUT_HID_PID: u16 = 0xFEED;
pub const NUT_HID_VID: u16 = 0xDEED;
pub const NUT_HID_VERSION: u16 = 0x0101;

pub const NUT_HID_MANUFACTURER: &str = "MLC Microline Consulting AB";
pub const NUT_HID_SERIALNUMBER: &str = "0";
pub const NUT_HID_PRODUCT: &str = "NUT UPS";

/// Version of the release, or "dev" for other builds
pub const VERSION: &str = env!("NUT_HID_VERSION");

/// Git commit this was built from
pub const COMMIT: &str = env!("NUT_HID_COMMIT");

/// Log target of messages meant for the windows event log
pub const EVENT_TARGET: &str = "event";
