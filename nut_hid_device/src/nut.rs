use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use constants::*;
use log::{debug, error, info, warn};

use rups::blocking::Connection;
use rups::{Auth, ClientError, ConfigBuilder, NutError};
use std::collections::HashSet;
use std::convert::TryInto;
use ups::*;

/// How long to ignore a forced shutdown that was set before we started
const FORCED_SHUTDOWN_DELAY: Duration = Duration::from_secs(180);

/// Charge in percent that must be confirmed before it is reported
const LOW_CHARGE: f64 = 10.0;

/// How long a low charge must last, nut refreshes the charge of usb devices every 30 seconds
const LOW_CHARGE_CONFIRM_TIME: Duration = Duration::from_secs(40);

/// How long to wait for contact on battery before reporting an empty battery,
/// same as DEADTIME + HOSTSYNC of a secondary nut client
const LOST_CONTACT_TIME: Duration = Duration::from_secs(30);

/// Windows only reads these when the device starts, which can be before the
/// network is up, so the last known values are saved
const DETAILS: [&str; 11] = [
    "ups.mfr",
    "ups.model",
    "ups.serial",
    "device.mfr",
    "device.model",
    "device.serial",
    "battery.type",
    "battery.voltage.nominal",
    "battery.mfr.date",
    "battery.charge.low",
    "battery.charge.warning",
];

type Details = BTreeMap<String, String>;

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
    details: Mutex<Details>,
    saved_state: Mutex<String>,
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

fn details_to_state(details: &Details) -> String {
    let lines: Vec<_> = details
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    lines.join("\n")
}

fn details_from_state(state: &str) -> Details {
    state
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.into(), value.into()))
        .collect()
}

/// Returns the reports that have changed
fn set_details(data: &mut DeviceData, details: &Details) -> Vec<(u8, Vec<u8>)> {
    let text = |name: &str| details.get(name).map(String::as_str);
    let percent = |name| text(name).and_then(parse_number).map(percent_report);

    for (id, value) in [
        (
            STRING_ID_MANUFACTURER,
            text("ups.mfr").or(text("device.mfr")),
        ),
        (
            STRING_ID_PRODUCT,
            text("ups.model").or(text("device.model")),
        ),
        (
            STRING_ID_SERIAL,
            text("ups.serial").or(text("device.serial")),
        ),
        (
            STRING_ID_CHEMISTRY,
            text("battery.type").map(windows_chemistry),
        ),
    ] {
        if let Some(value) = value {
            /* the longest text windows accepts */
            let value: String = value.chars().take(126).collect();
            data.set_string(id, &value);
        }
    }

    let mut changed = Vec::new();
    for (id, report) in [
        (REPORT_ID_REMNCAPACITYLIMIT, percent("battery.charge.low")),
        (
            REPORT_ID_WARNINGCAPACITYLIMIT,
            percent("battery.charge.warning"),
        ),
        (
            REPORT_ID_MANUFACTUREDATE,
            text("battery.mfr.date").and_then(parse_date),
        ),
    ] {
        if let Some(report) = report
            && data.reports.get(&id) != Some(&report)
        {
            data.reports.insert(id, report.clone());
            changed.push((id, report));
        }
    }
    changed
}

/// Most nut drivers use year/month/day, the order of the others isn't known
fn parse_date(value: &str) -> Option<Vec<u8>> {
    let mut parts = value.trim().split(['/', '-']);
    let mut next = || parts.next()?.parse::<u16>().ok();
    let (year, month, day) = (next()?, next()?, next()?);

    let valid = (1980..=2107).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && parts.next().is_none();
    valid.then(|| date_report(year, month, day))
}

/// Windows has its own four character names for the common types
fn windows_chemistry(battery_type: &str) -> &str {
    let lower = battery_type.to_lowercase();
    if lower.starts_with("pb") || lower.contains("lead") {
        "PbAc"
    } else if lower.starts_with("li") {
        "LION"
    } else {
        battery_type
    }
}

fn without_forced_shutdown(ups_status: &str) -> String {
    let values: Vec<_> = ups_status
        .split(' ')
        .filter(|value| *value != "FSD")
        .collect();
    values.join(" ")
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

    fn get_details(&mut self) -> Result<Details, ClientError> {
        let mut details = Details::new();
        for variable in DETAILS {
            if let Some(value) = self.get_str(variable)?
                && !value.trim().is_empty()
            {
                details.insert(variable.into(), value.trim().into());
            }
        }
        Ok(details)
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

        if let Some(value) = self.get_number("battery.runtime")? {
            self.pending
                .push_back((REPORT_ID_RUNTIMETOEMPTY, runtime_report(value)));
        }

        if let Some(value) = self.get_number("battery.voltage")? {
            self.pending
                .push_back((REPORT_ID_VOLTAGE, voltage_report(value)));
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
    fn connect(&self, state: &mut NutState) -> Result<(), ClientError> {
        let (connection, name) = connect(&self.device_config)?;
        state.connection = Some(connection);
        state.name = name;
        let details = state.get_details()?;
        let changed = set_details(&mut self.device.write().unwrap(), &details);
        state.pending.extend(changed);
        *self.details.lock().unwrap() = details;
        Ok(())
    }

    /// Get the details before windows asks for them
    fn load_details(&self) {
        let mut state = self.state.lock().unwrap();
        if let Err(err) = self.connect(&mut state) {
            warn!("Can't get the details, using the last known: {err}");
        }
        if let Some(connection) = state.connection.take()
            && let Err(err) = connection.close()
        {
            warn!("Failed to close connection: {}", err);
        }
    }

    /// Windows keeps showing the voltage from the start, so the current one would mislead
    fn set_nominal_voltage(&self) {
        let details = self.details.lock().unwrap();
        let nominal = details.get("battery.voltage.nominal");
        if let Some(value) = nominal.and_then(|value| parse_number(value)) {
            let reports = &mut self.device.write().unwrap().reports;
            reports.insert(REPORT_ID_VOLTAGE, voltage_report(value));
        }
    }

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

    fn take_changed_state(&self) -> Option<String> {
        let state = details_to_state(&self.details.lock().unwrap());
        let mut saved_state = self.saved_state.lock().unwrap();
        if *saved_state == state {
            return None;
        }
        *saved_state = state.clone();
        Some(state)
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
            if let Err(err) = self.connect(&mut state) {
                error!("Failed to connect {:?}", err);
                state.connection = None;
                state.push_lost_connection(&err.to_string());
                return state.pending.pop_front();
            }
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

pub fn new_nut_device(device_config: DeviceConfig) -> NutDevice {
    info!("Creating NUT backend");

    let mut data = ups::new_device_data(PresentStatus::unknown());

    let saved_state = device_config.saved_state.clone();
    let details = details_from_state(&saved_state);
    set_details(&mut data, &details);

    let device = NutDevice {
        device: RwLock::new(data),
        device_config: device_config,
        state: NutState::new().into(),
        power_changed: false.into(),
        details: details.into(),
        saved_state: saved_state.into(),
    };
    device.load_details();
    device.set_nominal_voltage();
    device
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn details_survive_a_restart() {
        let details = Details::from([
            ("battery.type".into(), "PbAcid".into()),
            ("ups.model".into(), "Model = 1500".into()),
        ]);
        let saved = details_from_state(&details_to_state(&details));
        assert_eq!(saved, details);

        let mut data = new_device_data(PresentStatus::unknown());
        set_details(&mut data, &saved);
        assert_eq!(data.product, "Model = 1500");
        assert_eq!(data.strings[&STRING_ID_CHEMISTRY], "PbAc");
        assert_eq!(data.manufacturer, NUT_HID_MANUFACTURER);
    }

    #[test]
    fn dates_to_reports() {
        assert_eq!(parse_date("2019/05/13"), Some(vec![0xAD, 0x4E]));
        assert_eq!(parse_date("2019-05-13"), Some(vec![0xAD, 0x4E]));
        for value in ["05/13/19", "2019/13/05", "2019/05", "not set", ""] {
            assert_eq!(parse_date(value), None);
        }
    }

    #[test]
    fn battery_types_known_to_windows() {
        for (value, expected) in [
            ("PbAc", "PbAc"),
            ("PbAcid", "PbAc"),
            ("Lead Acid", "PbAc"),
            ("Li-ion", "LION"),
            ("NiMH", "NiMH"),
        ] {
            assert_eq!(windows_chemistry(value), expected);
        }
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
