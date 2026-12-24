use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use binary_serde::recursive_array::RecursiveArray;
use binary_serde::{BinarySerde, BitfieldBitOrder, Endianness, binary_serde_bitfield};
use constants::*;
use log::{debug, error, info, warn};

use rups::blocking::Connection;
use rups::{Auth, ClientError, ConfigBuilder, NutError};
use std::collections::HashSet;
use std::convert::TryInto;

const STRING_ID_MANUFACTURER: u8 = 0x01;
const STRING_ID_PRODUCT: u8 = 0x02;
const STRING_ID_SERIAL: u8 = 0x03;
const REPORT_ID_IDENTIFICAITON: u8 = 0x01; // FEATURE ONLY
const REPORT_ID_PRESENTSTATUS: u8 = 0x07; // INPUT OR FEATURE(required by Windows)
const REPORT_ID_MANUFACTUREDATE: u8 = 0x09;
const REPORT_ID_REMAININGCAPACITY: u8 = 0x0C; // 12 INPUT OR FEATURE(required by Windows)
const REPORT_ID_RUNTIMETOEMPTY: u8 = 0x0D;
const REPORT_ID_FULLCHRGECAPACITY: u8 = 0x0E; // 14 FEATURE ONLY. Last Full Charge Capacity 
const REPORT_ID_REMNCAPACITYLIMIT: u8 = 0x11;
const REPORT_ID_CAPACITYMODE: u8 = 0x16;
const REPORT_ID_DESIGNCAPACITY: u8 = 0x17;

#[rustfmt::skip]
const UPS_REPORT_DESCRIPTOR: &[u8] = &[
    0x05, 0x84, // USAGE_PAGE (Power Device)
    0x09, 0x04, // USAGE (UPS)
    0xA1, 0x01, // COLLECTION (Application)
    0x09, 0x24, //   USAGE (PowerSummary)
    0xA1, 0x02, //   COLLECTION (Logical)
    0x75, 0x08, //     REPORT_SIZE (8)
    0x95, 0x01, //     REPORT_COUNT (1)
    0x15, 0x00, //     LOGICAL_MINIMUM (0)
    0x26, 0xFF, 0x00, //     LOGICAL_MAXIMUM (255)

    0x85, REPORT_ID_IDENTIFICAITON, //     REPORT_ID (4)

    0x09, 0xFE, //     USAGE (iProduct)
    0x79, STRING_ID_PRODUCT, //     STRING INDEX (2)
    0xB1, 0x23, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Nonvolatile, Bitfield)

    0x09, 0xFF, //     USAGE (iSerialNumber)
    0x79, STRING_ID_SERIAL, //  STRING INDEX (3)
    0xB1, 0x23, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Nonvolatile, Bitfield)

    0x09, 0xFD, //     USAGE (iManufacturer)
    0x79, STRING_ID_MANUFACTURER, //     STRING INDEX (1)
    0xB1, 0x23, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Nonvolatile, Bitfield)


    0x05, 0x85, //     USAGE_PAGE (Battery System) ====================
    0x85, REPORT_ID_CAPACITYMODE, //     REPORT_ID (22)
    0x09, 0x2C, //     USAGE (CapacityMode)
    0xB1, 0x23, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Nonvolatile, Bitfield)
    0x85, REPORT_ID_FULLCHRGECAPACITY, //     REPORT_ID (14)        
    0x09, 0x67, //     USAGE (FullChargeCapacity)
    0xB1, 0x83, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x85, REPORT_ID_DESIGNCAPACITY, //     REPORT_ID (23)
    0x09, 0x83, //     USAGE (DesignCapacity)
    0xB1, 0x83, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x85, REPORT_ID_REMAININGCAPACITY, //     REPORT_ID (12)
    0x09, 0x66, //     USAGE (RemainingCapacity)
    0x81, 0xA3, //     INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x66, //     USAGE (RemainingCapacity)
    0xB1, 0xA3, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x85, REPORT_ID_REMNCAPACITYLIMIT, //     REPORT_ID (17)
    0x09, 0x29, //     USAGE (RemainingCapacityLimit)
    0xB1, 0xA3, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x85, REPORT_ID_MANUFACTUREDATE, //     REPORT_ID (9)
    0x09, 0x85, //     USAGE (ManufacturerDate)
    0x75, 0x10, //     REPORT_SIZE (16)
    0x27, 0xFF, 0xFF, 0x00, 0x00, //     LOGICAL_MAXIMUM (65534)
    0xB1, 0xA3, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x85, REPORT_ID_RUNTIMETOEMPTY, //     REPORT_ID (13)    
    0x66, 0x01, 0x10, //     UNIT (SI Linear, Seconds)
    0x09, 0x68, //     USAGE (RunTimeToEmpty)  
    0x81, 0xA3, //     INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x68, //     USAGE (RunTimeToEmpty)
    0xB1, 0xA3, //     FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)      
    0x65, 0x00, //     UNIT (None)
    0x05, 0x84, //     USAGE_PAGE (Power Device)
    0x09, 0x02, //     USAGE (PresentStatus)
    0xA1, 0x02, //     COLLECTION (Logical)
    0x85, REPORT_ID_PRESENTSTATUS, //       REPORT_ID (7)
    0x05, 0x85, //       USAGE_PAGE (Battery System) =================
    0x09, 0x44, //       USAGE (Charging)
    0x75, 0x01, //       REPORT_SIZE (1)
    0x15, 0x00, //       LOGICAL_MINIMUM (0)
    0x25, 0x01, //       LOGICAL_MAXIMUM (1)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x44, //       USAGE (Charging)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x45, //       USAGE (Discharging)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x45, //       USAGE (Discharging)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0xD0, //       USAGE (ACPresent)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0xD0, //       USAGE (ACPresent)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0xD1, //       USAGE (BatteryPresent)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0xD1, //       USAGE (BatteryPresent)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x42, //       USAGE (BelowRemainingCapacityLimit)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x42, //       USAGE (BelowRemainingCapacityLimit)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x43, //       USAGE (RemainingTimeLimitExpired)
    0x81, 0xA2, //       INPUT (Data, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x43, //       USAGE (RemainingTimeLimitExpired)
    0xB1, 0xA2, //       FEATURE (Data, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)  
    0x09, 0x4B, //       USAGE (NeedReplacement)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x4B, //       USAGE (NeedReplacement)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)    
    0x09, 0xDB, //       USAGE (VoltageNotRegulated)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0xDB, //       USAGE (VoltageNotRegulated)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x46, //       USAGE (FullyCharged)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x46, //       USAGE (FullyCharged)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x47, //       USAGE (FullyDischarged)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x47, //       USAGE (FullyDischarged)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)    
    0x05, 0x84, //       USAGE_PAGE (Power Device) =================
    0x09, 0x68, //       USAGE (ShutdownRequested)
    0x81, 0xA2, //       INPUT (Data, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x68, //       USAGE (ShutdownRequested)
    0xB1, 0xA2, //       FEATURE (Data, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x69, //       USAGE (ShutdownImminent)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x69, //       USAGE (ShutdownImminent)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x73, //       USAGE (CommunicationLost)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x73, //       USAGE (CommunicationLost)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x09, 0x65, //       USAGE (Overload)
    0x81, 0xA3, //       INPUT (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Bitfield)
    0x09, 0x65, //       USAGE (Overload)
    0xB1, 0xA3, //       FEATURE (Constant, Variable, Absolute, No Wrap, Linear, No Preferred, No Null Position, Volatile, Bitfield)
    0x95, 0x02, //       REPORT_COUNT (2) // padding bits to make the report byte aligned
    0x81, 0x01, //       INPUT (Constant, Array, Absolute)
    0xB1, 0x01, //       FEATURE (Constant, Array, Absolute, No Wrap, Linear, Preferred State, No Null Position, Nonvolatile, Bitfield)
    0xC0,       //     END_COLLECTION
    0xC0,       //   END_COLLECTION
    0xC0        // END_COLLECTION
];

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[binary_serde_bitfield(order = BitfieldBitOrder::LsbFirst)]
struct PresentStatus {
    #[bits(1)]
    charging: bool, // bit 0x00
    #[bits(1)]
    discharging: bool, // bit 0x01
    #[bits(1)]
    ac_present: bool, // bit 0x02
    #[bits(1)]
    battery_present: bool, // bit 0x03
    #[bits(1)]
    below_remaining_capacity_limit: bool, // bit 0x04
    #[bits(1)]
    remaining_time_limit_expired: bool, // bit 0x05
    #[bits(1)]
    need_replacement: bool, // bit 0x06
    #[bits(1)]
    voltage_not_regulated: bool, // bit 0x07

    #[bits(1)]
    fully_charged: bool, // bit 0x08
    #[bits(1)]
    fully_discharged: bool, // bit 0x09
    #[bits(1)]
    shutdown_requested: bool, // bit 0x0A
    #[bits(1)]
    shutdown_imminent: bool, // bit 0x0B
    #[bits(1)]
    communication_lost: bool, // bit 0x0C
    #[bits(1)]
    overload: bool, // bit 0x0D
    #[bits(1)]
    unused1: bool,
    #[bits(1)]
    unused2: bool,
}

#[derive(Debug, Default, BinarySerde, PartialEq, Eq)]
struct Identification {
    i_product: u8,
    i_manufacturer: u8,
    i_serial: u8,
}

/// How long to ignore a forced shutdown that was set before we started
const FORCED_SHUTDOWN_DELAY: Duration = Duration::from_secs(180);

/// Charge in percent that must be confirmed before it is reported
const LOW_CHARGE: f64 = 10.0;

/// How long a low charge must last, nut refreshes the charge of usb devices every 30 seconds
const LOW_CHARGE_CONFIRM_TIME: Duration = Duration::from_secs(40);

/// How long to wait for contact on battery before reporting an empty battery,
/// same as DEADTIME + HOSTSYNC of a secondary nut client
const LOST_CONTACT_TIME: Duration = Duration::from_secs(30);

pub struct NutState {
    pending: VecDeque<(u8, Vec<u8>)>,
    connection: Option<Connection>,
    name: String,
    status: PresentStatus,
    started: Instant,
    seen_normal_status: bool,
    low_charge_since: Option<Instant>,
    lost_contact_since: Option<Instant>,
    lost_contact_expired: bool,
    ignored_forced_shutdown: bool,
    logged_in: Option<bool>,
}

pub struct NutDevice {
    device: RwLock<DeviceData>,
    device_config: DeviceConfig,
    state: Mutex<NutState>,
    power_changed: AtomicBool,
}

fn connect(config: &DeviceConfig) -> Result<(Connection, String), ClientError> {
    let auth = config
        .login
        .as_ref()
        .map(|login| Auth::new(login.username.clone(), Some(login.password.clone())));

    let config = ConfigBuilder::new()
        .with_auth(auth)
        .with_host((config.host.clone(), config.port as u16).try_into()?)
        .with_debug(false)
        .build();

    debug!("Connecting: {:?}", &config);
    let mut connection = Connection::new(&config)?;

    let ups = connection.list_ups()?;
    let (name, description) = ups
        .first()
        .ok_or(nut::ClientError::generic("No ups found"))?;

    debug!("Using ups {name} - {description}");

    Ok((connection, name.clone()))
}

fn parse_number(value: &str) -> Option<f64> {
    value.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

fn percent_report(value: f64) -> Vec<u8> {
    vec![value.round().clamp(0.0, 100.0) as u8]
}

fn without_forced_shutdown(ups_status: &str) -> String {
    let values: Vec<_> = ups_status
        .split(' ')
        .filter(|value| *value != "FSD")
        .collect();
    values.join(" ")
}

fn runtime_report(seconds: f64) -> Vec<u8> {
    let seconds = seconds.round().clamp(0.0, u16::MAX as f64) as u16;
    seconds.to_le_bytes().into()
}

impl NutState {
    fn new() -> Self {
        Self {
            connection: None,
            name: "".into(),
            pending: VecDeque::new(),
            status: PresentStatus::unknown(),
            started: Instant::now(),
            seen_normal_status: false,
            low_charge_since: None,
            lost_contact_since: None,
            lost_contact_expired: false,
            ignored_forced_shutdown: false,
            logged_in: None,
        }
    }

    /// Start over, what we knew can be outdated after sleep
    fn reset(&mut self) {
        /* the connection is likely dead, so don't wait for a logout */
        self.connection = None;
        *self = Self::new();
    }

    fn get_number(&mut self, variable: &str) -> Result<Option<f64>, ClientError> {
        let Some(value) = self.get_str(variable)? else {
            return Ok(None);
        };
        let number = parse_number(&value);
        if number.is_none() {
            warn!("Ignoring non numeric value for {}: {:?}", variable, value);
        }
        Ok(number)
    }

    fn lost_connection_report(&self) -> (u8, Vec<u8>) {
        (
            REPORT_ID_PRESENTSTATUS,
            struct_to_vec(self.status.with_communication_lost()),
        )
    }

    fn push_lost_connection(&mut self, reason: &str) {
        if self.lost_contact_since.is_none() {
            warn!(target: EVENT_TARGET, "No contact with the UPS: {reason}");
        }
        let since = self.lost_contact_since.get_or_insert_with(Instant::now);
        let expired = since.elapsed() >= LOST_CONTACT_TIME;

        if expired && self.status.on_battery() {
            if !self.lost_contact_expired {
                error!(target: EVENT_TARGET, "Lost contact while on battery, reporting an empty battery");
                self.lost_contact_expired = true;
            }
            self.pending
                .push_back((REPORT_ID_REMAININGCAPACITY, percent_report(0.0)));
        }
        let report = self.lost_connection_report();
        self.pending.push_back(report);
    }

    fn get_str(&mut self, variable: &str) -> Result<Option<String>, ClientError> {
        let connection = self.connection.as_mut().unwrap();
        match connection.get_var(&self.name, variable) {
            Err(ClientError::Nut(NutError::VarNotSupported)) => {
                debug!("Variable {} not supported", variable);
                return Ok(None);
            }
            Err(ClientError::Nut(NutError::Generic(err))) if err.contains("VAR-NOT-SUPPORTED") => {
                debug!("Variable {} not supported", variable);
                return Ok(None);
            }
            Err(err) => {
                error!("Failed to get {}: {}", variable, err);
                return Err(err);
            }
            Ok(status) => {
                return Ok(Some(status.value()));
            }
        };
    }

    /// Makes the primary wait for us, monitoring works without it
    fn log_in(&mut self) -> Result<(), ClientError> {
        let connection = self.connection.as_mut().unwrap();
        let result = match connection.login(&self.name) {
            Err(ClientError::Nut(err)) => Err(err),
            result => Ok(result?),
        };

        let logged_in = Some(result.is_ok());
        if self.logged_in != logged_in {
            match result {
                Ok(()) => info!(target: EVENT_TARGET, "Logged in to the NUT server"),
                Err(err) => {
                    warn!(target: EVENT_TARGET, "Failed to log in, continuing without login: {err}")
                }
            }
            self.logged_in = logged_in;
        }
        Ok(())
    }

    fn accept_forced_shutdown(&mut self, ups_status: &str) -> bool {
        if !ups_status.split(' ').any(|value| value == "FSD") {
            self.seen_normal_status |= !matches!(ups_status.trim(), "" | "WAIT");
            return true;
        }
        self.seen_normal_status || self.started.elapsed() >= FORCED_SHUTDOWN_DELAY
    }

    fn log_changes(&self, status: &PresentStatus, charge: Option<f64>) {
        let first = self.status == PresentStatus::unknown();

        if first || self.lost_contact_since.is_some() {
            info!(target: EVENT_TARGET, "Contact with the UPS established");
        }
        if status.shutdown_imminent {
            if !self.status.shutdown_imminent {
                error!(target: EVENT_TARGET, "NUT forces a shutdown, reporting an empty battery");
            }
        } else if status.on_battery() && !self.status.on_battery() {
            let charge = charge.map_or("unknown".into(), |charge| format!("{charge}%"));
            warn!(target: EVENT_TARGET, "UPS is on battery, charge {charge}");
        } else if self.status.on_battery() && !status.on_battery() {
            info!(target: EVENT_TARGET, "UPS is back on mains");
        }
    }

    fn accept_charge(&mut self, charge: f64, low_battery: bool) -> bool {
        if charge > LOW_CHARGE {
            self.low_charge_since = None;
            return true;
        }
        let since = self.low_charge_since.get_or_insert_with(Instant::now);
        low_battery || since.elapsed() >= LOW_CHARGE_CONFIRM_TIME
    }

    fn update(&mut self) -> Result<(), ClientError> {
        let ups_status = self.get_str("ups.status")?.or(Some("".into())).unwrap();
        let battery_charger_status = self
            .get_str("battery.charger.status")?
            .or(Some("".into()))
            .unwrap();

        let ups_status = if self.accept_forced_shutdown(&ups_status) {
            ups_status
        } else {
            if !self.ignored_forced_shutdown {
                warn!(target: EVENT_TARGET, "Ignoring a forced shutdown that was set before we started");
                self.ignored_forced_shutdown = true;
            }
            without_forced_shutdown(&ups_status)
        };

        let present_status = PresentStatus::from_status(&ups_status, &battery_charger_status);

        /* windows ignores the shutdown flag, but acts on an empty battery */
        let charge = if present_status.shutdown_imminent {
            Some(0.0)
        } else {
            let low_battery = present_status.below_remaining_capacity_limit;
            self.get_number("battery.charge")?.filter(|charge| {
                let first = self.low_charge_since.is_none();
                let accept = self.accept_charge(*charge, low_battery);
                if first && !accept {
                    warn!(target: EVENT_TARGET, "Waiting for a low charge of {charge}% to be confirmed");
                }
                accept
            })
        };

        if let Some(value) = charge {
            self.pending
                .push_back((REPORT_ID_REMAININGCAPACITY, percent_report(value)));
        }

        if let Some(value) = self.get_number("battery.charge.low")? {
            self.pending
                .push_back((REPORT_ID_REMNCAPACITYLIMIT, percent_report(value)));
        }

        if let Some(value) = self.get_number("battery.runtime")? {
            self.pending
                .push_back((REPORT_ID_RUNTIMETOEMPTY, runtime_report(value)));
        }

        /* no status yet says nothing about line power, so keep what we had */
        if matches!(ups_status.trim(), "" | "WAIT") {
            debug!("No ups status available");
            self.push_lost_connection("no status available");
            return Ok(());
        }

        debug!("Present status: {:?}", present_status);
        self.log_changes(&present_status, charge);
        self.status = present_status;
        self.lost_contact_since = None;
        self.lost_contact_expired = false;

        self.pending
            .push_back((REPORT_ID_PRESENTSTATUS, struct_to_vec(present_status)));
        Ok(())
    }
}

impl Drop for NutState {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.take()
            && let Err(err) = connection.close()
        {
            warn!("Failed to close connection: {}", err);
        }
    }
}

impl PresentStatus {
    fn unknown() -> PresentStatus {
        PresentStatus {
            ac_present: true,
            communication_lost: true,
            ..Default::default()
        }
    }

    fn on_battery(&self) -> bool {
        self.discharging && !self.ac_present
    }

    fn with_communication_lost(self) -> PresentStatus {
        PresentStatus {
            communication_lost: true,
            ..self
        }
    }

    fn from_status(ups_status: &str, battery_charger_status: &str) -> PresentStatus {
        let fields = ups_status.split(' ');
        let values = HashSet::<&str>::from_iter(fields);
        let forced_shutdown = values.contains("FSD");

        PresentStatus {
            charging: !forced_shutdown
                && (values.contains("CHRG") || battery_charger_status == "charging"),
            discharging: forced_shutdown
                || values.contains("OB")
                || values.contains("DISCHRG")
                || battery_charger_status == "discharging",
            ac_present: !forced_shutdown && values.contains("OL"),
            overload: values.contains("OVER"),
            fully_charged: values.contains("HB"),
            below_remaining_capacity_limit: values.contains("LB"),
            communication_lost: values.contains("OFF")
                || values.contains("WAIT")
                || ups_status == "",
            battery_present: !values.contains("BYPASS"),
            need_replacement: values.contains("RB"),
            shutdown_imminent: forced_shutdown,
            ..Default::default()
        }
    }
}

impl NutDevice {
    fn reset_if_power_changed(&self, state: &mut NutState) {
        if self.power_changed.swap(false, Ordering::Relaxed) {
            debug!("Power changed, starting over");
            state.reset();
        }
    }
}

impl Device for NutDevice {
    fn data(&self) -> &RwLock<DeviceData> {
        &self.device
    }

    fn power_changed(&self) {
        self.power_changed.store(true, Ordering::Relaxed);
    }

    fn read(&self) -> Option<(u8, Vec<u8>)> {
        /* get all pending */
        let mut state = self.state.lock().unwrap();
        self.reset_if_power_changed(&mut state);
        if let Some(report) = state.pending.pop_front() {
            return Some(report);
        }

        /* only update periodically */
        thread::sleep(Duration::from_secs(2));
        self.reset_if_power_changed(&mut state);

        let mut connected = false;
        if state.connection.is_none() {
            let (connection, name) = match connect(&self.device_config) {
                Err(err) => {
                    error!("Failed to connect {:?}", err);
                    state.push_lost_connection(&err.to_string());
                    return state.pending.pop_front();
                }
                Ok((connection, name)) => (connection, name),
            };
            state.connection = Some(connection);
            state.name = name;
            connected = true;
        }

        let result = if connected && self.device_config.login.is_some() {
            state.log_in()
        } else {
            Ok(())
        };

        if let Err(err) = result.and_then(|_| state.update()) {
            error!("Failed to update state: {}", err);
            let reason = err.to_string();
            let connection = state.connection.take().unwrap();

            if let Err(err) = connection.close() {
                warn!("Failed to close connection: {}", err);
            }

            state.pending.clear();
            state.push_lost_connection(&reason);
        }

        state.pending.pop_front()
    }
}

fn struct_to_vec<T: BinarySerde>(data: T) -> Vec<u8> {
    data.binary_serialize_to_array(Endianness::Little)
        .as_slice()
        .into()
}

pub fn new_nut_device(device_config: DeviceConfig) -> NutDevice {
    info!("Creating NUT backend");
    let mut device = DeviceData {
        reports: HashMap::new(),
        strings: HashMap::new(),
        vendor_id: NUT_HID_VID,
        product_id: NUT_HID_PID,
        version: NUT_HID_VERSION,
        manufacturer: NUT_HID_MANUFACTURER.into(),
        serial_number: NUT_HID_SERIALNUMBER.into(),
        product: NUT_HID_PRODUCT.into(),
        report_descriptor: UPS_REPORT_DESCRIPTOR.into(),
    };

    let identification = Identification {
        i_product: STRING_ID_PRODUCT,
        i_serial: STRING_ID_SERIAL,
        i_manufacturer: STRING_ID_MANUFACTURER,
    };

    device
        .reports
        .insert(REPORT_ID_IDENTIFICAITON, struct_to_vec(identification));

    let status = PresentStatus::unknown();

    device
        .reports
        .insert(REPORT_ID_PRESENTSTATUS, struct_to_vec(status));
    device.reports.insert(REPORT_ID_CAPACITYMODE, [2].into()); /* Percentage */

    device
        .reports
        .insert(REPORT_ID_DESIGNCAPACITY, [100].into());
    device
        .reports
        .insert(REPORT_ID_FULLCHRGECAPACITY, [100].into());

    NutDevice {
        device: RwLock::new(device),
        device_config: device_config,
        state: NutState::new().into(),
        power_changed: false.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn present_status_to_bytes() {
        let status = PresentStatus {
            discharging: true,
            shutdown_imminent: true,
            ..Default::default()
        };

        let data = struct_to_vec(status);

        assert_eq!(data, [0x02, 0x08]);
    }

    #[test]
    fn present_status_from_status() {
        let status = PresentStatus::from_status("CHRG DISCHRG OL", "");
        assert_eq!(
            status,
            PresentStatus {
                charging: true,
                discharging: true,
                ac_present: true,
                battery_present: true,
                ..Default::default()
            }
        );

        let status = PresentStatus::from_status("OL", "");
        assert_eq!(
            status,
            PresentStatus {
                ac_present: true,
                battery_present: true,
                ..Default::default()
            }
        );

        let status = PresentStatus::from_status("OL RB", "charging");
        assert_eq!(
            status,
            PresentStatus {
                charging: true,
                ac_present: true,
                need_replacement: true,
                battery_present: true,
                ..Default::default()
            }
        );

        let status = PresentStatus::from_status("OB OVER", "discharging");
        assert_eq!(
            status,
            PresentStatus {
                discharging: true,
                ac_present: false,
                overload: true,
                battery_present: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn on_battery_is_discharging() {
        let status = PresentStatus::from_status("OB LB", "");
        assert!(status.discharging);
        assert!(!status.ac_present);
        assert!(status.below_remaining_capacity_limit);
    }

    #[test]
    fn numbers_to_reports() {
        assert_eq!(parse_number("100.0"), Some(100.0));
        assert_eq!(parse_number(" 42 "), Some(42.0));
        assert_eq!(parse_number("nan"), None);
        assert_eq!(parse_number(""), None);

        assert_eq!(percent_report(99.6), [100]);
        assert_eq!(percent_report(-1.0), [0]);
        assert_eq!(percent_report(120.0), [100]);

        assert_eq!(runtime_report(1380.0), [0x64, 0x05]);
        assert_eq!(runtime_report(100000.0), [0xFF, 0xFF]);
    }

    #[test]
    fn lost_connection_keeps_last_status() {
        let device = new_nut_device(DeviceConfig::default());
        let mut state = device.state.lock().unwrap();

        /* never connected: line power, no battery, communication lost */
        assert_eq!(
            state.lost_connection_report(),
            (REPORT_ID_PRESENTSTATUS, vec![0x04, 0x10])
        );

        for ups_status in ["OL CHRG", "OB"] {
            let last = PresentStatus::from_status(ups_status, "");
            state.status = last;
            let expected = PresentStatus {
                communication_lost: true,
                ..last
            };
            assert_eq!(
                state.lost_connection_report(),
                (REPORT_ID_PRESENTSTATUS, struct_to_vec(expected))
            );
        }
    }

    #[test]
    fn identification() {
        let value = Identification {
            i_product: 1,
            i_manufacturer: 2,
            i_serial: 3,
            ..Default::default()
        };

        let data = struct_to_vec(value);

        assert_eq!(data, [0x01, 0x02, 0x03]);
    }

    #[test]
    fn print_report() {
        println!("{:x?}", UPS_REPORT_DESCRIPTOR);
    }

    #[test]
    fn forced_shutdown_is_reported_as_on_battery() {
        for ups_status in ["FSD OB LB", "FSD OL CHRG"] {
            assert_eq!(
                PresentStatus::from_status(ups_status, "charging"),
                PresentStatus {
                    discharging: true,
                    battery_present: true,
                    shutdown_imminent: true,
                    below_remaining_capacity_limit: ups_status.contains("LB"),
                    ..Default::default()
                }
            );
        }
    }

    fn state_started(ago: Duration) -> NutState {
        let mut state = NutState::new();
        state.started = Instant::now().checked_sub(ago).unwrap();
        state
    }

    #[test]
    fn forced_shutdown_set_before_start_is_delayed() {
        let mut state = state_started(Duration::ZERO);
        assert!(state.accept_forced_shutdown("WAIT"));
        assert!(!state.accept_forced_shutdown("FSD OL"));

        let mut state = state_started(FORCED_SHUTDOWN_DELAY);
        assert!(state.accept_forced_shutdown("FSD OL"));
    }

    #[test]
    fn forced_shutdown_after_normal_status_is_immediate() {
        let mut state = state_started(Duration::ZERO);
        assert!(state.accept_forced_shutdown("OL"));
        assert!(state.accept_forced_shutdown("FSD OL"));
    }

    #[test]
    fn forced_shutdown_can_be_removed_from_status() {
        assert_eq!(without_forced_shutdown("FSD OB LB"), "OB LB");
        assert_eq!(without_forced_shutdown("OL"), "OL");
    }

    #[test]
    fn low_charge_must_last() {
        let mut state = state_started(Duration::ZERO);
        assert!(state.accept_charge(55.0, false));
        assert!(!state.accept_charge(3.0, false));

        state.low_charge_since = Instant::now().checked_sub(LOW_CHARGE_CONFIRM_TIME);
        assert!(state.accept_charge(3.0, false));

        assert!(state.accept_charge(55.0, false));
        assert!(!state.accept_charge(3.0, false));
    }

    #[test]
    fn low_charge_with_low_battery_status_is_immediate() {
        let mut state = state_started(Duration::ZERO);
        assert!(state.accept_charge(3.0, true));
    }

    #[test]
    fn lost_contact_on_battery_is_reported_as_empty() {
        let on_battery = PresentStatus::from_status("OB", "");
        let on_mains = PresentStatus::from_status("OL CHRG", "");
        let expired = Instant::now().checked_sub(LOST_CONTACT_TIME);

        for (status, lost_contact_since, expected) in [
            (on_battery, expired, true),
            (on_battery, None, false),
            (on_mains, expired, false),
            (PresentStatus::unknown(), expired, false),
        ] {
            let mut state = state_started(Duration::ZERO);
            state.status = status;
            state.lost_contact_since = lost_contact_since;
            state.push_lost_connection("test");
            let empty = (REPORT_ID_REMAININGCAPACITY, vec![0]);
            assert_eq!(state.pending.contains(&empty), expected, "{status:?}");
        }
    }

    #[test]
    fn power_change_forgets_what_was_known() {
        let device = new_nut_device(DeviceConfig::default());
        let mut state = device.state.lock().unwrap();
        let expired = Instant::now().checked_sub(LOW_CHARGE_CONFIRM_TIME);
        state.status = PresentStatus::from_status("OB", "");
        state.low_charge_since = expired;
        state.lost_contact_since = expired;
        assert!(state.accept_forced_shutdown("OB"));

        device.reset_if_power_changed(&mut state);
        assert!(state.accept_forced_shutdown("FSD OL"));

        device.power_changed();
        device.reset_if_power_changed(&mut state);
        assert!(!state.accept_forced_shutdown("FSD OL"));
        assert!(!state.accept_charge(3.0, false));
        state.push_lost_connection("test");
        assert!(
            state
                .pending
                .iter()
                .all(|(id, _)| *id == REPORT_ID_PRESENTSTATUS)
        );
    }
}
