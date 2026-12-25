use std::collections::HashMap;

use binary_serde::recursive_array::RecursiveArray;
use binary_serde::{BinarySerde, BitfieldBitOrder, Endianness, binary_serde_bitfield};

use hid_descriptor::hid_types::id::usage::{
    battery_system::KnownUsage as Battery, power::KnownUsage as Power,
};
use hid_descriptor::hid_types::id::{
    IoFlags, KnownCollectionType as Collection, KnownUnit, KnownUsagePage as Page,
};
use hid_descriptor::*;

use super::DeviceData;
use super::constants::*;

pub const STRING_ID_MANUFACTURER: u8 = 0x01;
pub const STRING_ID_PRODUCT: u8 = 0x02;
pub const STRING_ID_SERIAL: u8 = 0x03;
pub const STRING_ID_CHEMISTRY: u8 = 0x04;
pub const REPORT_ID_IDENTIFICAITON: u8 = 0x01; // FEATURE ONLY
pub const REPORT_ID_PRESENTSTATUS: u8 = 0x07; // INPUT OR FEATURE(required by Windows)
pub const REPORT_ID_MANUFACTUREDATE: u8 = 0x09;
pub const REPORT_ID_VOLTAGE: u8 = 0x0A;
pub const REPORT_ID_CHEMISTRY: u8 = 0x0B;
pub const REPORT_ID_REMAININGCAPACITY: u8 = 0x0C; // 12 INPUT OR FEATURE(required by Windows)
pub const REPORT_ID_RUNTIMETOEMPTY: u8 = 0x0D;
pub const REPORT_ID_FULLCHRGECAPACITY: u8 = 0x0E; // 14 FEATURE ONLY. Last Full Charge Capacity 
pub const REPORT_ID_REMNCAPACITYLIMIT: u8 = 0x11;
pub const REPORT_ID_WARNINGCAPACITYLIMIT: u8 = 0x12;
pub const REPORT_ID_CAPACITYMODE: u8 = 0x16;
pub const REPORT_ID_DESIGNCAPACITY: u8 = 0x17;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[binary_serde_bitfield(order = BitfieldBitOrder::LsbFirst)]
pub struct PresentStatus {
    #[bits(1)]
    pub charging: bool, // bit 0x00
    #[bits(1)]
    pub discharging: bool, // bit 0x01
    #[bits(1)]
    pub ac_present: bool, // bit 0x02
    #[bits(1)]
    pub battery_present: bool, // bit 0x03
    #[bits(1)]
    pub below_remaining_capacity_limit: bool, // bit 0x04
    #[bits(1)]
    pub remaining_time_limit_expired: bool, // bit 0x05
    #[bits(1)]
    pub need_replacement: bool, // bit 0x06
    #[bits(1)]
    pub voltage_not_regulated: bool, // bit 0x07

    #[bits(1)]
    pub fully_charged: bool, // bit 0x08
    #[bits(1)]
    pub fully_discharged: bool, // bit 0x09
    #[bits(1)]
    pub shutdown_requested: bool, // bit 0x0A
    #[bits(1)]
    pub shutdown_imminent: bool, // bit 0x0B
    #[bits(1)]
    pub communication_lost: bool, // bit 0x0C
    #[bits(1)]
    pub overload: bool, // bit 0x0D
    #[bits(1)]
    pub unused1: bool,
    #[bits(1)]
    pub unused2: bool,
}

#[derive(Debug, Default, BinarySerde, PartialEq, Eq)]
pub struct Identification {
    pub i_product: u8,
    pub i_serial: u8,
    pub i_manufacturer: u8,
}

pub fn struct_to_vec<T: BinarySerde>(data: T) -> Vec<u8> {
    data.binary_serialize_to_array(Endianness::Little)
        .as_slice()
        .into()
}

pub fn percent_report(value: f64) -> Vec<u8> {
    vec![value.round().clamp(0.0, 100.0) as u8]
}

pub fn runtime_report(seconds: f64) -> Vec<u8> {
    let seconds = seconds.round().clamp(0.0, u16::MAX as f64) as u16;
    seconds.to_le_bytes().into()
}

pub fn voltage_report(volts: f64) -> Vec<u8> {
    let centivolts = (volts * 100.0).round().clamp(0.0, u16::MAX as f64) as u16;
    centivolts.to_le_bytes().into()
}

pub fn date_report(year: u16, month: u16, day: u16) -> Vec<u8> {
    let date = (year - 1980) * 512 + month * 32 + day;
    date.to_le_bytes().into()
}

/// The unit of voltage is 10⁻⁷ V
const CENTIVOLT_EXPONENT: i32 = 5;

const FIXED: IoFlags = IoFlags::constant().variable().no_preferred_state();
const READ_ONLY: IoFlags = FIXED.volatile();
const WRITABLE: IoFlags = IoFlags::data().variable().no_preferred_state().volatile();
const CAPACITY: IoFlags = IoFlags::constant().variable().volatile();

/// A value that is sent on changes and can also be read
fn input_and_feature(id: impl Into<u16>, flags: IoFlags) -> [DescriptorBytes; 4] {
    let id = id.into();
    [usage(id), input(flags), usage(id), feature(flags)]
}

fn identification() -> Vec<DescriptorBytes> {
    vec![
        report_id(REPORT_ID_IDENTIFICAITON),
        usage(Power::IProduct),
        string_index(STRING_ID_PRODUCT.into()),
        feature(FIXED),
        usage(Power::ISerialNumber),
        string_index(STRING_ID_SERIAL.into()),
        feature(FIXED),
        usage(Power::IManufacturer),
        string_index(STRING_ID_MANUFACTURER.into()),
        feature(FIXED),
    ]
}

fn battery() -> Vec<DescriptorBytes> {
    let mut items = vec![
        usage_page(Page::BatterySystem),
        report_id(REPORT_ID_CAPACITYMODE),
        usage(Battery::CapacityMode),
        feature(FIXED),
        report_id(REPORT_ID_FULLCHRGECAPACITY),
        usage(Battery::FullChargeCapacity),
        feature(CAPACITY),
        report_id(REPORT_ID_DESIGNCAPACITY),
        usage(Battery::DesignCapacity),
        feature(CAPACITY),
        report_id(REPORT_ID_REMAININGCAPACITY),
    ];
    items.extend(input_and_feature(Battery::RemainingCapacity, READ_ONLY));
    items.extend([
        report_id(REPORT_ID_CHEMISTRY),
        usage(Battery::IDeviceChemistry),
        string_index(STRING_ID_CHEMISTRY.into()),
        feature(FIXED),
        report_id(REPORT_ID_REMNCAPACITYLIMIT),
    ]);
    items.extend(input_and_feature(
        Battery::RemainingCapacityLimit,
        READ_ONLY,
    ));
    items.extend([report_id(REPORT_ID_WARNINGCAPACITYLIMIT)]);
    items.extend(input_and_feature(Battery::WarningCapacityLimit, READ_ONLY));
    items.extend([
        report_size(16),
        logical_maximum(0xFFFF),
        report_id(REPORT_ID_MANUFACTUREDATE),
    ]);
    items.extend(input_and_feature(Battery::ManufacturerDate, READ_ONLY));
    items.extend([
        report_id(REPORT_ID_RUNTIMETOEMPTY),
        unit(KnownUnit::Seconds),
    ]);
    items.extend(input_and_feature(Battery::RunTimeToEmpty, READ_ONLY));
    items.extend([
        usage_page(Page::Power),
        report_id(REPORT_ID_VOLTAGE),
        unit(KnownUnit::Voltage),
        unit_exponent(CENTIVOLT_EXPONENT),
    ]);
    items.extend(input_and_feature(Power::Voltage, READ_ONLY));
    items.extend([unit(KnownUnit::None), unit_exponent(0)]);
    items
}

/// Must have the same order as [`PresentStatus`]
fn present_status() -> Vec<DescriptorBytes> {
    let mut items = vec![
        usage_page(Page::Power),
        usage(Power::PresentStatus),
        collection(Collection::Logical),
        report_id(REPORT_ID_PRESENTSTATUS),
        report_size(1),
        logical_minimum(0),
        logical_maximum(1),
        usage_page(Page::BatterySystem),
    ];
    for (id, flags) in [
        (Battery::Charging, READ_ONLY),
        (Battery::Discharging, READ_ONLY),
        (Battery::AcPresent, READ_ONLY),
        (Battery::BatteryPresent, READ_ONLY),
        (Battery::BelowRemainingCapacityLimit, READ_ONLY),
        (Battery::RemainingTimeLimitExpired, WRITABLE),
        (Battery::NeedReplacement, READ_ONLY),
        (Battery::VoltageNotRegulated, READ_ONLY),
        (Battery::FullyCharged, READ_ONLY),
        (Battery::FullyDischarged, READ_ONLY),
    ] {
        items.extend(input_and_feature(id, flags));
    }

    items.extend([usage_page(Page::Power)]);
    for (id, flags) in [
        (Power::ShutdownRequested, WRITABLE),
        (Power::ShutdownImminent, READ_ONLY),
        (Power::CommunicationLost, READ_ONLY),
        (Power::Overload, READ_ONLY),
    ] {
        items.extend(input_and_feature(id, flags));
    }

    /* padding to a full byte */
    items.extend([
        report_count(2),
        input(IoFlags::constant()),
        feature(IoFlags::constant()),
        end_collection(),
    ]);
    items
}

fn report_descriptor() -> Vec<DescriptorBytes> {
    let mut items = vec![
        usage_page(Page::Power),
        usage(Power::Ups),
        collection(Collection::Application),
        usage(Power::PowerSummary),
        collection(Collection::Logical),
        report_size(8),
        report_count(1),
        logical_minimum(0),
        logical_maximum(0xFF),
    ];
    items.extend(identification());
    items.extend(battery());
    items.extend(present_status());
    items.extend([end_collection(), end_collection()]);
    items
}

impl DeviceData {
    pub fn set_string(&mut self, id: u8, value: &str) {
        match id {
            STRING_ID_MANUFACTURER => self.manufacturer = value.into(),
            STRING_ID_PRODUCT => self.product = value.into(),
            STRING_ID_SERIAL => self.serial_number = value.into(),
            _ => (),
        }
        self.strings.insert(id, value.into());
    }
}

/// What a UPS looks like to Windows, without the values that change
pub fn new_device_data(status: PresentStatus) -> DeviceData {
    let identification = Identification {
        i_product: STRING_ID_PRODUCT,
        i_serial: STRING_ID_SERIAL,
        i_manufacturer: STRING_ID_MANUFACTURER,
    };

    DeviceData {
        reports: HashMap::from([
            (REPORT_ID_IDENTIFICAITON, struct_to_vec(identification)),
            (REPORT_ID_PRESENTSTATUS, struct_to_vec(status)),
            (REPORT_ID_CAPACITYMODE, vec![2]), /* Percentage */
            (REPORT_ID_CHEMISTRY, vec![STRING_ID_CHEMISTRY]),
            (REPORT_ID_DESIGNCAPACITY, percent_report(100.0)),
            (REPORT_ID_FULLCHRGECAPACITY, percent_report(100.0)),
        ]),
        strings: HashMap::from([
            (STRING_ID_PRODUCT, NUT_HID_PRODUCT.into()),
            (STRING_ID_SERIAL, NUT_HID_SERIALNUMBER.into()),
            (STRING_ID_MANUFACTURER, NUT_HID_MANUFACTURER.into()),
        ]),
        vendor_id: NUT_HID_VID,
        product_id: NUT_HID_PID,
        version: NUT_HID_VERSION,
        manufacturer: NUT_HID_MANUFACTURER.into(),
        serial_number: NUT_HID_SERIALNUMBER.into(),
        product: NUT_HID_PRODUCT.into(),
        report_descriptor: concatenate_bytes(report_descriptor()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use expect_test::expect;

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
    fn identification() {
        let value = Identification {
            i_product: 1,
            i_serial: 2,
            i_manufacturer: 3,
            ..Default::default()
        };

        let data = struct_to_vec(value);

        assert_eq!(data, [0x01, 0x02, 0x03]);
    }

    /// Run with the environment variable UPDATE_EXPECT=1 to accept changes
    #[test]
    fn report_descriptor_is_unchanged() {
        let items: String = report_descriptor()
            .iter()
            .map(|item| format!("{item:02x?}\n"))
            .collect();

        expect![[r#"
            [05, 84]
            [09, 04]
            [a1, 01]
            [09, 24]
            [a1, 02]
            [75, 08]
            [95, 01]
            [15, 00]
            [26, ff, 00]
            [85, 01]
            [09, fe]
            [79, 02]
            [b1, 23]
            [09, ff]
            [79, 03]
            [b1, 23]
            [09, fd]
            [79, 01]
            [b1, 23]
            [05, 85]
            [85, 16]
            [09, 2c]
            [b1, 23]
            [85, 0e]
            [09, 67]
            [b1, 83]
            [85, 17]
            [09, 83]
            [b1, 83]
            [85, 0c]
            [09, 66]
            [81, a3]
            [09, 66]
            [b1, a3]
            [85, 0b]
            [09, 89]
            [79, 04]
            [b1, 23]
            [85, 11]
            [09, 29]
            [81, a3]
            [09, 29]
            [b1, a3]
            [85, 12]
            [09, 8c]
            [81, a3]
            [09, 8c]
            [b1, a3]
            [75, 10]
            [27, ff, ff, 00, 00]
            [85, 09]
            [09, 85]
            [81, a3]
            [09, 85]
            [b1, a3]
            [85, 0d]
            [66, 01, 10]
            [09, 68]
            [81, a3]
            [09, 68]
            [b1, a3]
            [05, 84]
            [85, 0a]
            [67, 21, d1, f0, 00]
            [55, 05]
            [09, 30]
            [81, a3]
            [09, 30]
            [b1, a3]
            [65, 00]
            [55, 00]
            [05, 84]
            [09, 02]
            [a1, 02]
            [85, 07]
            [75, 01]
            [15, 00]
            [25, 01]
            [05, 85]
            [09, 44]
            [81, a3]
            [09, 44]
            [b1, a3]
            [09, 45]
            [81, a3]
            [09, 45]
            [b1, a3]
            [09, d0]
            [81, a3]
            [09, d0]
            [b1, a3]
            [09, d1]
            [81, a3]
            [09, d1]
            [b1, a3]
            [09, 42]
            [81, a3]
            [09, 42]
            [b1, a3]
            [09, 43]
            [81, a2]
            [09, 43]
            [b1, a2]
            [09, 4b]
            [81, a3]
            [09, 4b]
            [b1, a3]
            [09, db]
            [81, a3]
            [09, db]
            [b1, a3]
            [09, 46]
            [81, a3]
            [09, 46]
            [b1, a3]
            [09, 47]
            [81, a3]
            [09, 47]
            [b1, a3]
            [05, 84]
            [09, 68]
            [81, a2]
            [09, 68]
            [b1, a2]
            [09, 69]
            [81, a3]
            [09, 69]
            [b1, a3]
            [09, 73]
            [81, a3]
            [09, 73]
            [b1, a3]
            [09, 65]
            [81, a3]
            [09, 65]
            [b1, a3]
            [95, 02]
            [81, 01]
            [b1, 01]
            [c0]
            [c0]
            [c0]
        "#]]
        .assert_eq(&items);
    }
}
