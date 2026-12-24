use std::panic;

use log::*;
use nut_hid_device::constants::EVENT_TARGET;
use wdk::println;
use windows::Win32::System::EventLog::{
    DeregisterEventSource, EVENTLOG_ERROR_TYPE, EVENTLOG_INFORMATION_TYPE, EVENTLOG_WARNING_TYPE,
    RegisterEventSourceW, ReportEventW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Registered by the cli when it installs the driver
const EVENT_SOURCE: PCWSTR = w!("NutHid");
const EVENT_ID: u32 = 1;

fn report_event(level: Level, message: &str) -> windows::core::Result<()> {
    let event_type = match level {
        Level::Error => EVENTLOG_ERROR_TYPE,
        Level::Warn => EVENTLOG_WARNING_TYPE,
        _ => EVENTLOG_INFORMATION_TYPE,
    };
    let message = HSTRING::from(message);
    let strings = [PCWSTR(message.as_ptr())];

    unsafe {
        let source = RegisterEventSourceW(None, EVENT_SOURCE)?;
        let result = ReportEventW(
            source,
            event_type,
            0,
            EVENT_ID,
            None,
            0,
            Some(&strings),
            None,
        );
        DeregisterEventSource(source)?;
        result
    }
}

pub struct WdkLogger;

impl log::Log for WdkLogger {
    fn enabled(&self, _metadata: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            println!("{} - {}", record.level(), record.args());
        }
        if record.target() == EVENT_TARGET
            && let Err(err) = report_event(record.level(), &record.args().to_string())
        {
            println!("Failed to write to event log: {err}");
        }
    }

    fn flush(&self) {}
}

impl WdkLogger {
    pub fn init() {
        static LOGGER: WdkLogger = WdkLogger;

        log::set_max_level(LevelFilter::Debug);
        match log::set_logger(&LOGGER) {
            Err(err) => {
                println!("Failed to init logger: {:?}", err);
            }
            Ok(_) => (),
        }

        panic::set_hook(Box::new(|info| {
            error!(target: EVENT_TARGET, "Internal error, {info}");
        }));
    }
}
