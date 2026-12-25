/* 53c0d411-cfb1-4d29-8f81-e705f3ac17a1 */
pub const DEVPROP_NUTHID_GUID: wdk_sys::GUID = wdk_sys::GUID {
    Data1: 0x53c0d411,
    Data2: 0xcfb1,
    Data3: 0x4d29,
    Data4: [0x8f, 0x81, 0xe7, 0x05, 0xf3, 0xac, 0x17, 0xa1],
};

pub const DEVPROP_NUTHID_KEY_HOST: u32 = 2;
pub const DEVPROP_NUTHID_KEY_PORT: u32 = 3;
pub const DEVPROP_NUTHID_KEY_BACKEND: u32 = 4;
pub const DEVPROP_NUTHID_KEY_USERNAME: u32 = 5;
/// Saved by the driver, for the next time it starts
pub const DEVPROP_NUTHID_KEY_SAVED_STATE: u32 = 6;

/// The password is not a device property, since all users can read those
pub const PASSWORD_KEY: &str = "SOFTWARE\\NutHid";
pub const PASSWORD_VALUE: &str = "Password";
