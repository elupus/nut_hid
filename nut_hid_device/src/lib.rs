use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

pub mod constants;
pub mod dummy;
pub mod mini;
pub mod nut;
mod ups;

#[derive(Default)]

pub struct DeviceData {
    pub reports: HashMap<u8, Vec<u8>>,
    pub strings: HashMap<u8, String>,
    pub vendor_id: u16,
    pub product_id: u16,
    pub version: u16,
    pub manufacturer: String,
    pub serial_number: String,
    pub product: String,
    pub report_descriptor: Vec<u8>,
}

pub struct Login {
    pub username: String,
    pub password: String,
}

/// What the device calls itself, empty if not known
#[derive(Clone, Default)]
pub struct Names {
    pub manufacturer: String,
    pub product: String,
    pub serial_number: String,
}

#[derive(Default)]
pub struct DeviceConfig {
    pub host: String,
    pub port: u32,
    pub backend: String,
    pub login: Option<Login>,
    /// Names from the last time, windows only asks for them at start
    pub names: Names,
}

pub trait Device: Send + Sync {
    fn data(&self) -> &RwLock<DeviceData>;
    fn read(&self) -> Option<(u8, Vec<u8>)>;

    /// Called when the device powers down or up, like for sleep
    fn power_changed(&self) {}

    /// The names to use the next time the device starts, if they have changed
    fn take_changed_names(&self) -> Option<Names> {
        None
    }
}

pub fn from_config(config: DeviceConfig) -> Result<Arc<dyn Device>, DeviceError> {
    match config.backend.as_str() {
        "nut" => Ok(Arc::new(nut::new_nut_device(config))),
        "dummy" => Ok(Arc::new(dummy::new_dummy_device())),
        "mini" => Ok(Arc::new(mini::new_mini_device())),
        _ => Err(DeviceError::InvalidBackend),
    }
}

pub enum DeviceError {
    InvalidBackend,
}
