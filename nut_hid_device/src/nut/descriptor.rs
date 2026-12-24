use hid_descriptor::hid_types::id::usage::{
    battery_system::KnownUsage as Battery, power::KnownUsage as Power,
};
use hid_descriptor::hid_types::id::{
    IoFlags, KnownCollectionType as Collection, KnownUnit, KnownUsagePage as Page,
};
use hid_descriptor::*;

use super::*;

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
        report_id(REPORT_ID_REMNCAPACITYLIMIT),
        usage(Battery::RemainingCapacityLimit),
        feature(READ_ONLY),
        report_size(16),
        logical_maximum(0xFFFF),
        report_id(REPORT_ID_MANUFACTUREDATE),
        usage(Battery::ManufacturerDate),
        feature(READ_ONLY),
        report_id(REPORT_ID_RUNTIMETOEMPTY),
        unit(KnownUnit::Seconds),
    ]);
    items.extend(input_and_feature(Battery::RunTimeToEmpty, READ_ONLY));
    items.push(unit(KnownUnit::None));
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

    items.push(usage_page(Page::Power));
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

pub fn report_descriptor() -> Vec<u8> {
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
    concatenate_bytes(items).collect()
}
