use std::collections::VecDeque;
use std::sync::{Mutex, RwLock};
use std::thread;
use std::time::Duration;

use log::info;

use super::ups::*;
use super::{Device, DeviceData};

pub struct DummyDevice {
    device: RwLock<DeviceData>,
    pending: Mutex<VecDeque<(u8, Vec<u8>)>>,
}

impl Device for DummyDevice {
    fn data(&self) -> &RwLock<DeviceData> {
        &self.device
    }

    fn read(&self) -> Option<(u8, Vec<u8>)> {
        /* get all pending */
        let mut pending = self.pending.lock().unwrap();
        if let Some(report) = pending.pop_front() {
            thread::sleep(Duration::from_secs(2));
            return Some(report);
        }

        pending.push_back((REPORT_ID_REMAININGCAPACITY, vec![80]));
        pending.push_back((REPORT_ID_REMAININGCAPACITY, vec![70]));
        pending.push_back((REPORT_ID_REMAININGCAPACITY, vec![60]));
        pending.push_back((REPORT_ID_REMAININGCAPACITY, vec![50]));
        pending.push_back((REPORT_ID_REMAININGCAPACITY, vec![60]));
        pending.push_back((REPORT_ID_REMAININGCAPACITY, vec![70]));
        pending.pop_front()
    }
}

pub fn new_dummy_device() -> DummyDevice {
    info!("Creating Dummy backend");
    let mut device = new_device_data(PresentStatus {
        ac_present: true,
        battery_present: true,
        ..Default::default()
    });
    device.reports.extend([
        (REPORT_ID_REMAININGCAPACITY, percent_report(90.0)),
        (REPORT_ID_RUNTIMETOEMPTY, runtime_report(121.0)),
        (REPORT_ID_REMNCAPACITYLIMIT, percent_report(20.0)),
        (REPORT_ID_WARNINGCAPACITYLIMIT, percent_report(50.0)),
        (REPORT_ID_MANUFACTUREDATE, date_report(2024, 2, 29)),
        (REPORT_ID_VOLTAGE, voltage_report(24.0)),
    ]);
    device.set_string(STRING_ID_CHEMISTRY, "PbAc");

    DummyDevice {
        device: RwLock::new(device),
        pending: Mutex::new(VecDeque::new()),
    }
}
