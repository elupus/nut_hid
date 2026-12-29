use std::slice;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DICS_FLAG_CONFIGSPECIFIC, DICS_PROPCHANGE, DIF_PROPERTYCHANGE, DIF_REGISTERDEVICE,
    DIINSTALLDEVICE_FLAGS, DiInstallDevice, DiUninstallDevice, GUID_DEVCLASS_HIDCLASS, HDEVINFO,
    SETUP_DI_DEVICE_CREATION_FLAGS, SP_CLASSINSTALL_HEADER, SP_DEVINFO_DATA, SP_PROPCHANGE_PARAMS,
    SPDRP_HARDWAREID, SetupDiCallClassInstaller, SetupDiCreateDeviceInfoList,
    SetupDiCreateDeviceInfoW, SetupDiOpenDeviceInfoW, SetupDiSetClassInstallParamsW,
    SetupDiSetDevicePropertyW, SetupDiSetDeviceRegistryPropertyW,
};
use windows::Win32::Foundation::{ERROR_NO_SUCH_DEVINST, ERROR_NOT_FOUND, HWND};
use windows::core::{BOOL, Error, Owned, PCWSTR, Result};

use crate::constants::*;
use crate::password;
use crate::properties::PropertiesStore;

/// A device known to Windows, present or not
pub struct Device {
    set: Owned<HDEVINFO>,
    info: SP_DEVINFO_DATA,
}

impl Device {
    fn empty() -> Result<Self> {
        Ok(Self {
            set: unsafe { Owned::new(SetupDiCreateDeviceInfoList(None, None)?) },
            info: SP_DEVINFO_DATA {
                cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            },
        })
    }

    pub fn open(instance_id: PCWSTR) -> Result<Option<Self>> {
        let mut device = Self::empty()?;
        let result = unsafe {
            SetupDiOpenDeviceInfoW(*device.set, instance_id, None, 0, Some(&mut device.info))
        };
        match result {
            Err(err) if err.code() == ERROR_NO_SUCH_DEVINST.to_hresult() => Ok(None),
            result => result.map(|_| Some(device)),
        }
    }

    fn register(instance_id: PCWSTR) -> Result<Self> {
        let mut device = Self::empty()?;
        let hardware_ids: Vec<u8> = HARDWARE_ID
            .encode_utf16()
            .chain([0, 0])
            .flat_map(u16::to_ne_bytes)
            .collect();
        unsafe {
            SetupDiCreateDeviceInfoW(
                *device.set,
                instance_id,
                &GUID_DEVCLASS_HIDCLASS,
                DEVICE_DESCRIPTION,
                None,
                SETUP_DI_DEVICE_CREATION_FLAGS(0),
                Some(&mut device.info),
            )?;
            SetupDiSetDeviceRegistryPropertyW(
                *device.set,
                &mut device.info,
                SPDRP_HARDWAREID,
                Some(&hardware_ids),
            )?;
            SetupDiCallClassInstaller(DIF_REGISTERDEVICE, *device.set, Some(&device.info))?;
        }
        Ok(device)
    }

    fn set_properties(&self, properties: &PropertiesStore) -> Result<()> {
        for property in properties.get() {
            unsafe {
                let data = slice::from_raw_parts(
                    property.Buffer as *const u8,
                    property.BufferSize as usize,
                );
                SetupDiSetDevicePropertyW(
                    *self.set,
                    &self.info,
                    &property.CompKey.Key,
                    property.Type,
                    Some(data),
                    0,
                )?;
            }
        }
        Ok(())
    }

    fn install(&self) -> Result<bool> {
        let mut need_reboot = BOOL::default();
        unsafe {
            DiInstallDevice(
                None,
                *self.set,
                &self.info,
                None,
                DIINSTALLDEVICE_FLAGS(0),
                Some(&mut need_reboot),
            )?;
        }
        Ok(need_reboot.as_bool())
    }

    fn restart(&self) -> Result<()> {
        let params = SP_PROPCHANGE_PARAMS {
            ClassInstallHeader: SP_CLASSINSTALL_HEADER {
                cbSize: size_of::<SP_CLASSINSTALL_HEADER>() as u32,
                InstallFunction: DIF_PROPERTYCHANGE,
            },
            StateChange: DICS_PROPCHANGE,
            Scope: DICS_FLAG_CONFIGSPECIFIC,
            HwProfile: 0,
        };
        unsafe {
            SetupDiSetClassInstallParamsW(
                *self.set,
                Some(&self.info),
                Some(&params.ClassInstallHeader),
                size_of::<SP_PROPCHANGE_PARAMS>() as u32,
            )?;
            SetupDiCallClassInstaller(DIF_PROPERTYCHANGE, *self.set, Some(&self.info))
        }
    }

    fn uninstall(&self) -> Result<bool> {
        let mut need_reboot = BOOL::default();
        unsafe {
            DiUninstallDevice(
                HWND::default(),
                *self.set,
                &self.info,
                0,
                Some(&mut need_reboot),
            )?;
        }
        Ok(need_reboot.as_bool())
    }
}

/// Create the permanent device, or update its settings if it exists
pub fn create_permanent(properties: &PropertiesStore) -> Result<()> {
    if let Some(device) = Device::open(PERMANENT_INSTANCE_ID)? {
        println!("Updating device");
        device.set_properties(properties)?;
        device.restart()?;
        println!("Device updated");
        return Ok(());
    }

    println!("Creating device");
    let device = Device::register(PERMANENT_INSTANCE_ID)?;
    let result = device
        .set_properties(properties)
        .and_then(|_| device.install());
    match result {
        Ok(true) => println!("Device created, reboot required to complete"),
        Ok(false) => println!("Device created"),
        Err(err) => {
            let _ = device.uninstall();
            return Err(err);
        }
    }
    Ok(())
}

pub fn reload() -> Result<()> {
    let Some(device) = Device::open(PERMANENT_INSTANCE_ID)? else {
        return Err(Error::new(
            ERROR_NOT_FOUND.to_hresult(),
            "There is no virtual battery, run config first",
        ));
    };
    device.restart()?;
    println!("Virtual battery restarted");
    Ok(())
}

pub fn delete() -> Result<()> {
    password::remove()?;

    let mut found = false;
    let mut need_reboot = false;
    for instance_id in [PERMANENT_INSTANCE_ID, TEMPORARY_INSTANCE_ID] {
        if let Some(device) = Device::open(instance_id)? {
            println!("Deleting device");
            need_reboot |= device.uninstall()?;
            found = true;
        }
    }

    if !found {
        println!("No device to delete");
    } else if need_reboot {
        println!("Device deleted, reboot required to complete");
    } else {
        println!("Device deleted");
    }
    Ok(())
}
