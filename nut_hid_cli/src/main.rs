use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::{ffi::c_void, thread::sleep, time::Duration};

mod battery;
mod constants;
mod device;
mod install;
mod password;
mod properties;
mod report;
mod status;
use constants::*;
use properties::*;

use windows::Win32::Devices::Enumeration::Pnp::SwDeviceClose;
use windows::Win32::Devices::Properties::DEVPKEY_Device_LocationInfo;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_NOT_FOUND, S_OK};
use windows::{
    Win32::Devices::Enumeration::Pnp::{
        HSWDEVICE, SW_DEVICE_CREATE_INFO, SW_DEVICE_LIFETIME, SWDeviceCapabilitiesDriverRequired,
        SWDeviceCapabilitiesRemovable, SWDeviceCapabilitiesSilentInstall, SWDeviceLifetimeHandle,
        SwDeviceCreate, SwDeviceSetLifetime,
    },
    core::HRESULT,
};

use windows_strings::{PCWSTR, w};

type CallbackData = Result<String, HRESULT>;

use clap::{Args, Parser, Subcommand};

/// Shows a UPS from a NUT server as a battery in Windows
#[derive(Parser)]
#[command(version = nut_hid_device::constants::VERSION, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Args)]
#[command(arg_required_else_help = true)]
struct ConfigArgs {
    /// Where the UPS data comes from, dummy and mini are only for testing
    #[arg(long, value_parser = ["nut", "dummy", "mini"])]
    backend: String,

    /// NUT server to connect to
    #[arg(long, required_if_eq("backend", "nut"))]
    host: Option<String>,

    /// Port of the NUT server
    #[arg(long, default_value_t = 3493)]
    port: u32,

    /// Log in to the NUT server, so that it waits for this computer to shut down.
    /// The password is asked for, or read from stdin
    #[arg(long)]
    username: Option<String>,

    /// Create a temporary device and remove it after this many seconds
    #[arg(long, hide = true)]
    delay: Option<u64>,
}

#[derive(Subcommand)]
enum Commands {
    /// Set up the virtual battery, or change its settings
    Config(ConfigArgs),

    /// Restart the virtual battery with its current settings
    Reload,

    /// Delete the virtual battery and its settings
    Delete,

    /// Install the driver and remove other versions of it
    Install {
        /// Driver to install, defaults to the one next to this program
        inf: Option<PathBuf>,
    },

    /// Delete the virtual battery and remove the driver
    Uninstall,

    /// Show the driver, the virtual battery and what the UPS reports
    Status,

    /// Show everything useful for a bug report
    Report,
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

fn config(args: ConfigArgs) -> windows::core::Result<()> {
    let mut properties = PropertiesStore::new();
    let host = args.host.unwrap_or_default();

    properties.add_string(DEVPROP_NUTHID_GUID, DEVPROP_NUTHID_KEY_HOST, &host);
    properties.add_string(
        DEVPROP_NUTHID_GUID,
        DEVPROP_NUTHID_KEY_BACKEND,
        &args.backend,
    );
    properties.add_u32(DEVPROP_NUTHID_GUID, DEVPROP_NUTHID_KEY_PORT, args.port);
    properties.add_string(
        DEVPROP_NUTHID_GUID,
        DEVPROP_NUTHID_KEY_USERNAME,
        args.username.as_deref().unwrap_or_default(),
    );

    /* the saved state can be from another server */
    properties.add_string(DEVPROP_NUTHID_GUID, DEVPROP_NUTHID_KEY_SAVED_STATE, "");

    let location = if args.backend == "nut" {
        format!("{}:{}", host, args.port)
    } else {
        args.backend.clone()
    };
    let DEVPROPKEY { fmtid, pid } = DEVPKEY_Device_LocationInfo;
    properties.add_string(fmtid, pid, &location);

    if install::installed_drivers()?.is_empty() {
        return Err(windows::core::Error::new(
            ERROR_NOT_FOUND.to_hresult(),
            "The driver is not installed, run install first",
        ));
    }

    let Some(delay) = args.delay else {
        if device::Device::open(TEMPORARY_INSTANCE_ID)?.is_some() {
            device::delete()?;
        }
        update_password(&args.username)?;
        device::create_permanent(&properties)?;
        battery::warn_if_not_shutting_down();
        return Ok(());
    };

    if device::Device::open(PERMANENT_INSTANCE_ID)?.is_some() {
        return Err(windows::core::Error::new(
            ERROR_ALREADY_EXISTS.to_hresult(),
            "There is already a permanent device, delete it first",
        ));
    }
    update_password(&args.username)?;
    create_temporary(&properties, delay);
    password::remove()
}

fn update_password(username: &Option<String>) -> windows::core::Result<()> {
    if username.is_some() {
        password::store(&password::read()?)
    } else {
        password::remove()
    }
}

fn create_temporary(properties: &PropertiesStore, delay: u64) {
    println!("Creating temporary device");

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
        properties,
        sender.into(),
    )
    .unwrap();

    println!("Waiting for device");
    let device_instance_id = receiver
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();

    println!("Waiting for use of device {device_instance_id}");
    device.set_lifetime(SWDeviceLifetimeHandle).unwrap();
    sleep(Duration::from_secs(delay));
    drop(device);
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
        Commands::Config(config_args) => config(config_args),
        Commands::Delete => device::delete(),
        Commands::Install { inf } => install::install(inf),
        Commands::Reload => device::reload(),
        Commands::Report => report::report(),
        Commands::Status => status::status(),
        Commands::Uninstall => device::delete().and_then(|_| install::uninstall()),
    };

    if let Err(err) = result {
        eprintln!("Failed: {}", describe_error(&err));
        std::process::exit(1);
    }
}
