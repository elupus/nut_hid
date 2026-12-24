use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::{ffi::c_void, thread::sleep, time::Duration};

mod constants;
mod install;
mod properties;
mod status;
use constants::*;
use properties::*;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DiUninstallDevice, SP_DEVINFO_DATA, SetupDiCreateDeviceInfoList, SetupDiOpenDeviceInfoW,
};
use windows::Win32::Devices::Enumeration::Pnp::SwDeviceClose;
use windows::Win32::Foundation::{ERROR_NO_SUCH_DEVINST, HWND, S_OK};
use windows::core::{BOOL, Owned};
use windows::{
    Win32::Devices::Enumeration::Pnp::{
        HSWDEVICE, SW_DEVICE_CREATE_INFO, SW_DEVICE_LIFETIME, SWDeviceCapabilitiesDriverRequired,
        SWDeviceCapabilitiesRemovable, SWDeviceCapabilitiesSilentInstall, SWDeviceLifetimeHandle,
        SWDeviceLifetimeParentPresent, SwDeviceCreate, SwDeviceSetLifetime,
    },
    core::HRESULT,
};

use windows_strings::{PCWSTR, w};

type CallbackData = Result<String, HRESULT>;

use clap::{Args, Parser, Subcommand};

/// Simple program to greet a person
#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Args)]
struct CreateArgs {
    /// Backend to use
    #[arg(long, default_value = "dummy")]
    backend: String,

    /// Host to connect to if supported
    #[arg(long, default_value = "localhost")]
    host: String,

    /// Port to connect to if supported
    #[arg(long, default_value_t = 3493)]
    port: u32,

    /// How long to wait before removing device
    #[arg(long)]
    delay: Option<u64>,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a new device
    Create(CreateArgs),

    /// Delete the created device
    Delete,

    /// Install the driver and remove other versions of it
    Install {
        /// Driver to install, defaults to the one next to this program
        inf: Option<PathBuf>,
    },

    /// Delete the created device and remove the driver
    Uninstall,

    /// Show the driver, the device and what the UPS reports
    Status,
}

struct HswDevice {
    pub handle: HSWDEVICE,
    sender: *const Sender<CallbackData>,
}

impl Drop for HswDevice {
    fn drop(&mut self) {
        println!("Closing device");

        unsafe {
            SwDeviceClose(self.handle);
            drop(Arc::from_raw(self.sender));
        }
    }
}

impl HswDevice {
    extern "system" fn callback(
        _device: HSWDEVICE,
        result: HRESULT,
        context: *const c_void,
        device_instance_id: PCWSTR,
    ) {
        println!("Device created: {}", unsafe {
            device_instance_id.to_string().unwrap()
        });

        let sender = context as *const Sender<CallbackData>;
        unsafe {
            Arc::increment_strong_count(sender);
        }
        let sender = unsafe { Arc::from_raw(context as *const Sender<CallbackData>) };

        if result == S_OK {
            let id = unsafe { device_instance_id.to_string().unwrap() };
            sender.send(Ok(id)).unwrap();
        } else {
            sender.send(Err(result)).unwrap();
        }
    }

    fn create(
        enumerator_name: PCWSTR,
        parent_device_instance: PCWSTR,
        info: &SW_DEVICE_CREATE_INFO,
        properties: &PropertiesStore,
        sender: Arc<Sender<CallbackData>>,
    ) -> Result<Self, HRESULT> {
        let sender = Arc::into_raw(sender);
        let device = unsafe {
            SwDeviceCreate(
                enumerator_name,
                parent_device_instance,
                info,
                Some(properties.get()),
                Some(Self::callback),
                Some(sender as *const c_void),
            )
        }?;

        Ok(HswDevice {
            handle: device,
            sender: sender,
        })
    }

    fn set_lifetime(&self, lifetime: SW_DEVICE_LIFETIME) -> Result<(), HRESULT> {
        unsafe {
            SwDeviceSetLifetime(self.handle, lifetime)?;
            Ok(())
        }
    }
}

fn create(args: CreateArgs) {
    println!("Creating device");

    let mut properties = PropertiesStore::new();

    properties.add_string(DEVPROP_NUTHID_GUID, DEVPROP_NUTHID_KEY_HOST, &args.host);
    properties.add_string(
        DEVPROP_NUTHID_GUID,
        DEVPROP_NUTHID_KEY_BACKEND,
        &args.backend,
    );
    properties.add_u32(DEVPROP_NUTHID_GUID, DEVPROP_NUTHID_KEY_PORT, args.port);

    println!("With properties {:?}", properties);

    let info = SW_DEVICE_CREATE_INFO {
        cbSize: size_of::<SW_DEVICE_CREATE_INFO>() as u32,
        pszInstanceId: INSTANCE_ID,
        pszzHardwareIds: HARDWARE_IDS,
        pszzCompatibleIds: w!(""),
        pszDeviceDescription: DEVICE_DESCRIPTION,
        CapabilityFlags: (SWDeviceCapabilitiesRemovable.0
            + SWDeviceCapabilitiesSilentInstall.0
            + SWDeviceCapabilitiesDriverRequired.0) as u32,
        ..Default::default()
    };

    let (sender, receiver): (Sender<CallbackData>, _) = channel();

    let device = HswDevice::create(
        ENUMERATOR_NAME,
        PARENT_DEVICE_INSTANCE,
        &info,
        &properties,
        sender.into(),
    )
    .unwrap();

    println!("Waiting for device");
    let device_instance_id = receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();

    if args.delay.is_some() {
        println!("Waiting for use of device {device_instance_id}");
        device.set_lifetime(SWDeviceLifetimeHandle).unwrap();
        sleep(Duration::from_secs(args.delay.unwrap()));
    } else {
        println!("Leaving device connected");
        device.set_lifetime(SWDeviceLifetimeParentPresent).unwrap();
    }
    drop(device);
}

fn delete() -> windows::core::Result<()> {
    let mut info = SP_DEVINFO_DATA {
        cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    let mut need_reboot = BOOL::default();

    unsafe {
        let devices = Owned::new(SetupDiCreateDeviceInfoList(None, None)?);

        match SetupDiOpenDeviceInfoW(*devices, DEVICE_INSTANCE_ID, None, 0, Some(&mut info)) {
            Err(err) if err.code() == ERROR_NO_SUCH_DEVINST.to_hresult() => {
                println!("No device to delete");
                return Ok(());
            }
            result => result?,
        }

        println!("Deleting device");
        DiUninstallDevice(HWND::default(), *devices, &info, 0, Some(&mut need_reboot))?;
    }

    if need_reboot.as_bool() {
        println!("Device deleted, reboot required to complete");
    } else {
        println!("Device deleted");
    }
    Ok(())
}

/// Windows only has messages for the setup errors (0xE000xxxx) in their HRESULT form
fn describe_error(err: &windows::core::Error) -> String {
    let code = err.code().0 as u32;
    if code & 0xFFFF_0000 == 0xE000_0000 {
        let code = HRESULT((0x800F_0000 | (code & 0xFFFF)) as i32);
        return windows::core::Error::from(code).to_string();
    }
    err.to_string()
}

fn main() {
    let args = Cli::parse();

    let result = match args.command {
        Commands::Create(create_args) => {
            create(create_args);
            Ok(())
        }
        Commands::Delete => delete(),
        Commands::Install { inf } => install::install(inf),
        Commands::Status => status::status(),
        Commands::Uninstall => delete().and_then(|_| install::uninstall()),
    };

    if let Err(err) = result {
        eprintln!("Failed: {}", describe_error(&err));
        std::process::exit(1);
    }
}
