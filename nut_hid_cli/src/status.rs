use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DEVNODE_STATUS_FLAGS, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Child,
    CM_Get_DevNode_PropertyW, CM_Get_DevNode_Status, CM_Get_Device_IDW,
    CM_Get_Device_Interface_ListW, CM_LOCATE_DEVNODE_NORMAL, CM_LOCATE_DEVNODE_PHANTOM,
    CM_Locate_DevNodeW, CM_PROB, CR_SUCCESS, DN_HAS_PROBLEM, DN_STARTED,
};
use windows::Win32::Devices::HumanInterfaceDevice::{GUID_DEVINTERFACE_HID, HidD_GetFeature};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_DriverInfPath, DEVPKEY_Device_DriverVersion, DEVPROPTYPE,
};
use windows::Win32::Foundation::{DEVPROPKEY, GENERIC_READ, HANDLE, MAX_PATH};
use windows::Win32::System::Power::GUID_DEVICE_BATTERY;
use windows::core::{GUID, HSTRING, Result};

use crate::battery;
use crate::constants::*;
use crate::install::installed_drivers;

const RUNNING: &str = "running";

const REPORT_ID_PRESENTSTATUS: u8 = 0x07;
const REPORT_ID_REMAININGCAPACITY: u8 = 0x0C;
const REPORT_ID_RUNTIMETOEMPTY: u8 = 0x0D;

const STATUS_CHARGING: u16 = 1 << 0x00;
const STATUS_DISCHARGING: u16 = 1 << 0x01;
const STATUS_AC_PRESENT: u16 = 1 << 0x02;
const STATUS_NEED_REPLACEMENT: u16 = 1 << 0x06;
const STATUS_SHUTDOWN_IMMINENT: u16 = 1 << 0x0B;
const STATUS_COMMUNICATION_LOST: u16 = 1 << 0x0C;
const STATUS_OVERLOAD: u16 = 1 << 0x0D;

pub fn from_wide(value: &[u16]) -> String {
    let len = value.iter().position(|c| *c == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..len])
}

pub struct DevNode {
    instance: u32,
    present: bool,
}

impl DevNode {
    pub fn find() -> Option<Self> {
        for (flags, present) in [
            (CM_LOCATE_DEVNODE_NORMAL, true),
            (CM_LOCATE_DEVNODE_PHANTOM, false),
        ] {
            for id in [PERMANENT_INSTANCE_ID, TEMPORARY_INSTANCE_ID] {
                let mut instance = 0;
                let result = unsafe { CM_Locate_DevNodeW(&mut instance, id, flags) };
                if result == CR_SUCCESS {
                    return Some(Self { instance, present });
                }
            }
        }
        None
    }

    fn property(&self, key: &DEVPROPKEY) -> Option<Vec<u8>> {
        let mut data = vec![0u8; 8192];
        let mut len = data.len() as u32;
        let mut kind = DEVPROPTYPE::default();
        let result = unsafe {
            CM_Get_DevNode_PropertyW(
                self.instance,
                key,
                &mut kind,
                Some(data.as_mut_ptr()),
                &mut len,
                0,
            )
        };
        data.truncate(len as usize);
        (result == CR_SUCCESS).then_some(data)
    }

    fn string(&self, key: &DEVPROPKEY) -> Option<String> {
        let data = self.property(key)?;
        let wide: Vec<_> = data
            .chunks_exact(2)
            .map(|c| u16::from_ne_bytes([c[0], c[1]]))
            .collect();
        Some(from_wide(&wide))
    }

    fn number(&self, key: &DEVPROPKEY) -> Option<u32> {
        let data = self.property(key)?;
        Some(u32::from_ne_bytes(data.try_into().ok()?))
    }

    /// Host and port of the nut server, if one is used
    pub fn server(&self) -> Option<(String, u16)> {
        let backend = self.string(&key(DEVPROP_NUTHID_KEY_BACKEND))?;
        let host = self.string(&key(DEVPROP_NUTHID_KEY_HOST))?;
        let port = self.number(&key(DEVPROP_NUTHID_KEY_PORT))?;
        (backend == "nut").then_some((host, port as u16))
    }

    /// Manufacturer and model the driver last got from the UPS
    fn saved_names(&self) -> [Option<String>; 2] {
        let saved = self
            .string(&key(DEVPROP_NUTHID_KEY_SAVED_STATE))
            .unwrap_or_default();
        let value = |name| {
            saved
                .lines()
                .filter_map(|line| line.split_once('='))
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        };
        [
            value("ups.mfr").or(value("device.mfr")),
            value("ups.model").or(value("device.model")),
        ]
    }

    fn state(&self) -> String {
        if !self.present {
            return "not present".into();
        }

        let mut status = CM_DEVNODE_STATUS_FLAGS::default();
        let mut problem = CM_PROB::default();
        let result = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, self.instance, 0) };
        if result != CR_SUCCESS {
            return "unknown".into();
        }

        if status.0 & DN_HAS_PROBLEM.0 != 0 {
            format!("failed, problem code {}", problem.0)
        } else if status.0 & DN_STARTED.0 != 0 {
            RUNNING.into()
        } else {
            "not started".into()
        }
    }

    /// Open an interface of the device windows creates for our reports
    fn open_child(&self, interface: &GUID, access: u32) -> Option<File> {
        let mut child = 0;
        let mut id = [0u16; MAX_PATH as usize];
        let mut paths = [0u16; 1024];
        unsafe {
            if CM_Get_Child(&mut child, self.instance, 0) != CR_SUCCESS
                || CM_Get_Device_IDW(child, &mut id, 0) != CR_SUCCESS
                || CM_Get_Device_Interface_ListW(
                    interface,
                    &HSTRING::from(from_wide(&id)),
                    &mut paths,
                    CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
                ) != CR_SUCCESS
            {
                return None;
            }
        }

        OpenOptions::new()
            .access_mode(access)
            .share_mode(3)
            .open(from_wide(&paths))
            .ok()
    }
}

fn read_report(hid: &File, report_id: u8) -> Option<u16> {
    let mut data = [0u8; 64];
    data[0] = report_id;
    let success = unsafe {
        HidD_GetFeature(
            HANDLE(hid.as_raw_handle()),
            data.as_mut_ptr().cast(),
            data.len() as u32,
        )
    };
    (success != 0).then_some(u16::from_le_bytes([data[1], data[2]]))
}

fn describe_power(status: u16) -> String {
    let flag = |mask| status & mask != 0;

    let mut power = vec![if flag(STATUS_AC_PRESENT) {
        "on mains"
    } else {
        "on battery"
    }];
    for (mask, text) in [
        (STATUS_CHARGING, "charging"),
        (STATUS_DISCHARGING, "discharging"),
        (STATUS_OVERLOAD, "overloaded"),
        (STATUS_NEED_REPLACEMENT, "battery needs replacement"),
        (STATUS_SHUTDOWN_IMMINENT, "shutdown forced by nut"),
    ] {
        if flag(mask) {
            power.push(text);
        }
    }
    power.join(", ")
}

fn inf_version(path: &Path) -> Option<String> {
    let content = fs::read(path).ok()?;
    let content = String::from_utf8_lossy(&content);
    let line = content
        .lines()
        .find(|line| line.trim_start().starts_with("DriverVer"))?;
    Some(line.rsplit(',').next()?.trim().into())
}

pub fn print_field(name: &str, value: &str) {
    println!("{:<10}{value}", format!("{name}:"));
}

fn print_driver(device: Option<&DevNode>) -> Result<()> {
    if let Some(device) = device
        && let Some(version) = device.string(&DEVPKEY_Device_DriverVersion)
        && let Some(inf) = device.string(&DEVPKEY_Device_DriverInfPath)
    {
        print_field("Driver", &format!("{version} ({inf})"));
        return Ok(());
    }

    let drivers = installed_drivers()?;
    if drivers.is_empty() {
        print_field("Driver", "not installed");
    }
    for path in drivers {
        let version = inf_version(&path).unwrap_or("unknown version".into());
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        print_field("Driver", &format!("{version} ({name})"));
    }
    Ok(())
}

fn key(pid: u32) -> DEVPROPKEY {
    DEVPROPKEY {
        fmtid: DEVPROP_NUTHID_GUID,
        pid,
    }
}

fn print_settings(device: &DevNode) {
    let unknown = || "unknown".to_string();

    let backend = device
        .string(&key(DEVPROP_NUTHID_KEY_BACKEND))
        .unwrap_or_else(unknown);
    if backend != "nut" {
        print_field("Backend", &backend);
        return;
    }

    let host = device
        .string(&key(DEVPROP_NUTHID_KEY_HOST))
        .unwrap_or_else(unknown);
    let port = device
        .number(&key(DEVPROP_NUTHID_KEY_PORT))
        .map_or_else(unknown, |port| port.to_string());
    print_field("Backend", &format!("{backend}, {host}:{port}"));

    let username = device.string(&key(DEVPROP_NUTHID_KEY_USERNAME));
    if let Some(username) = username.filter(|username| !username.is_empty()) {
        print_field("Login", &username);
    }
}

fn print_ups(hid: &File) {
    let Some(status) = read_report(hid, REPORT_ID_PRESENTSTATUS) else {
        print_field("UPS", "unknown");
        return;
    };

    let lost = status & STATUS_COMMUNICATION_LOST != 0;
    let last_known = if lost { " (last known)" } else { "" };
    print_field("UPS", if lost { "no data" } else { "connected" });

    let Some(charge) = read_report(hid, REPORT_ID_REMAININGCAPACITY) else {
        if !lost {
            print_field("Power", &describe_power(status));
        }
        print_field("Battery", "unknown");
        return;
    };

    let runtime = read_report(hid, REPORT_ID_RUNTIMETOEMPTY)
        .map(|seconds| format!(", {} min left", seconds / 60))
        .unwrap_or_default();
    print_field("Power", &format!("{}{last_known}", describe_power(status)));
    print_field("Battery", &format!("{charge}%{runtime}{last_known}"));
}

fn is_outdated(shown: &[Option<String>], saved: &[Option<String>]) -> bool {
    /* the driver cuts long names, so only compare the start */
    shown.iter().zip(saved).any(|(shown, saved)| {
        saved.as_ref().is_some_and(|saved| {
            let shown = shown.as_deref().unwrap_or_default();
            shown.is_empty() || !saved.starts_with(shown)
        })
    })
}

pub fn status() -> Result<()> {
    let device = DevNode::find();
    print_driver(device.as_ref())?;

    let Some(device) = device else {
        print_field("Device", "not set up, run config");
        return Ok(());
    };
    let state = device.state();
    print_field("Device", &state);
    print_settings(&device);

    if state == RUNNING {
        match device.open_child(&GUID_DEVINTERFACE_HID, 0) {
            Some(hid) => print_ups(&hid),
            None => print_field("UPS", "unknown, can't open the device"),
        }
        if let Some(file) = device.open_child(&GUID_DEVICE_BATTERY, GENERIC_READ.0) {
            let names = battery::print_details(file);
            if names.is_some_and(|names| is_outdated(&names, &device.saved_names())) {
                println!(
                    "\nWindows shows old details of the UPS. To update them, run as administrator:\n  \
                     nut_hid_cli reload"
                );
            }
        }
    }
    battery::warn_if_not_shutting_down();
    Ok(())
}
