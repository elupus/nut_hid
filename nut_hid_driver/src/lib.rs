use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::{slice, string::String};

use wdk_sys::STATUS_NOT_SUPPORTED;
use wdk_sys::{
    _HID_DESCRIPTOR__HID_DESCRIPTOR_DESC_LIST, _WDF_IO_QUEUE_DISPATCH_TYPE,
    _WDF_TRI_STATE::WdfUseDefault, HID_DESCRIPTOR, HID_DEVICE_ATTRIBUTES, NT_ERROR, NT_SUCCESS,
    NTSTATUS, PCUNICODE_STRING, PDRIVER_OBJECT, STATUS_INVALID_BUFFER_SIZE,
    STATUS_INVALID_PARAMETER, STATUS_NOT_IMPLEMENTED, STATUS_SUCCESS, ULONG, UNICODE_STRING, WCHAR,
    WDF_DRIVER_CONFIG, WDF_IO_QUEUE_CONFIG, WDF_IO_QUEUE_DISPATCH_TYPE, WDF_NO_HANDLE,
    WDF_NO_OBJECT_ATTRIBUTES, WDF_OBJECT_ATTRIBUTES, WDF_OBJECT_CONTEXT_TYPE_INFO,
    WDF_PNPPOWER_EVENT_CALLBACKS, WDF_POWER_DEVICE_STATE, WDFDEVICE, WDFDEVICE_INIT, WDFDRIVER,
    WDFOBJECT, WDFQUEUE, WDFREQUEST, call_unsafe_wdf_function_binding,
};

mod backports;
mod constants;
mod hid;
mod logger;
mod password;
mod wdf;

use hid::*;
use log::{debug, error, info, warn};
use nut_hid_device::constants::{COMMIT, EVENT_TARGET, VERSION};
use nut_hid_device::*;
use std::sync::mpsc::{Sender, channel};
use wdf::*;

struct Worker {
    sender: Option<Sender<(u32, WdfRequest)>>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    fn new(device: Arc<dyn Device>, wdf_device: WdfDevice) -> Self {
        info!("Spawning worker thread");
        let (sender, receiver) = channel();
        let handle = thread::spawn(move || {
            debug!("Worker thread started");
            for (io_control_code, mut request) in receiver {
                match evt_io_device_control_device(&mut request, io_control_code, &*device) {
                    Ok(()) => request.complete(STATUS_SUCCESS),
                    Err(e) => request.complete(e),
                }
                if let Some(names) = device.take_changed_names() {
                    save_names(wdf_device.get(), &names);
                }
            }
            debug!("Worker thread closing");
        });

        Self {
            sender: Some(sender),
            handle: Some(handle),
        }
    }

    fn send(&self, io_control_code: u32, request: WdfRequest) {
        if let Some(sender) = &self.sender
            && sender.send((io_control_code, request)).is_err()
        {
            warn!("Failed to send to worker, worker has stopped");
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // The thread runs until the channel is closed
        drop(self.sender.take());

        if let Some(handle) = self.handle.take() {
            debug!("Joining thread");
            let _ = handle.join();
            debug!("Thread joined");
        }
    }
}

struct DeviceContext {
    hid_device: Arc<dyn Device>,
    hid_device_desc: HID_DESCRIPTOR,
    hid_device_attr: HID_DEVICE_ATTRIBUTES,
    worker: Worker,
}

static DEVICE_CONTEXT_TYPE_INFO: WdfContextTypeInfo =
    WdfContextTypeInfo::new::<DeviceContext>(c"DeviceContext");

impl WdfContext for DeviceContext {
    fn get_type_info() -> &'static WDF_OBJECT_CONTEXT_TYPE_INFO {
        DEVICE_CONTEXT_TYPE_INFO.get()
    }
}

unsafe fn unicode_string_to_rust(string: UNICODE_STRING) -> String {
    // Translate UTF16 string to rust string
    let number_of_slice_elements = {
        string.Length as usize
            / core::mem::size_of_val(
                // SAFETY: This dereference is safe since `Buffer` is:
                //         * provided by `DriverEntry` and is never null
                //         * a valid pointer to `Buffer`'s type
                &unsafe { *string.Buffer },
            )
    };

    String::from_utf16_lossy(unsafe {
        // SAFETY: This is safe because:
        //         1. `string.Buffer` is valid for reads for `number_of_slice_elements` *
        //            `core::mem::size_of::<WCHAR>()` bytes, and is guaranteed to be aligned and it
        //            must be properly aligned.
        //         2. `registry_path.Buffer` points to `number_of_slice_elements` consecutive
        //            properly initialized values of type `WCHAR`.
        //         3. Windows does not mutate the memory referenced by the returned slice for for
        //            its entire lifetime.
        //         4. The total size, `number_of_slice_elements` * `core::mem::size_of::<WCHAR>()`,
        //            of the slice must be no larger than `isize::MAX`. This is proven by the below
        //            `debug_assert!`.
        debug_assert!(
            isize::try_from(number_of_slice_elements * core::mem::size_of::<WCHAR>()).is_ok()
        );
        slice::from_raw_parts(string.Buffer, number_of_slice_elements)
    })
}

fn wdf_io_queue_config_init_default_queue(
    dispatch_type: WDF_IO_QUEUE_DISPATCH_TYPE,
) -> WDF_IO_QUEUE_CONFIG {
    let mut config = WDF_IO_QUEUE_CONFIG {
        Size: core::mem::size_of::<WDF_IO_QUEUE_CONFIG>() as ULONG,
        PowerManaged: WdfUseDefault,
        DefaultQueue: 1,
        DispatchType: dispatch_type,
        ..WDF_IO_QUEUE_CONFIG::default()
    };
    if dispatch_type == _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel {
        config.Settings.Parallel.NumberOfPresentedRequests = ULONG::MAX
    }
    config
}

fn wdf_device_create(
    mut device_init: *mut WDFDEVICE_INIT,
    attributes: &mut WDF_OBJECT_ATTRIBUTES,
) -> Result<WDFDEVICE, NTSTATUS> {
    let ntstatus: NTSTATUS;
    let mut device: WDFDEVICE = WDF_NO_HANDLE.cast();

    unsafe {
        // SAFETY: This is safe because:
        //       1. `device_init` is provided by `EvtDriverDeviceAdd` and is never null
        //       2. the argument receiving `WDF_NO_OBJECT_ATTRIBUTES` is allowed to be
        //          null
        //       3. `device_handle_output` is expected to be null
        ntstatus = call_unsafe_wdf_function_binding!(
            WdfDeviceCreate,
            &mut device_init,
            attributes,
            &mut device,
        );

        if !NT_SUCCESS(ntstatus) {
            warn!("WdfDeviceCreate failed: {ntstatus:#02x}");
            return Err(ntstatus);
        }
        assert!(!device.is_null());
    }
    Ok(device)
}

/// Why the device failed to start
type StartError = (&'static str, NTSTATUS);

fn get_device_config(device: WDFDEVICE) -> Result<DeviceConfig, StartError> {
    let host = wdf_device_query_property_string(
        device,
        constants::DEVPROP_NUTHID_GUID,
        constants::DEVPROP_NUTHID_KEY_HOST,
    )
    .map_err(|status| ("can't read the host setting", status))?;

    let port = wdf_device_query_property_u32(
        device,
        constants::DEVPROP_NUTHID_GUID,
        constants::DEVPROP_NUTHID_KEY_PORT,
    )
    .map_err(|status| ("can't read the port setting", status))?;

    let backend = wdf_device_query_property_string(
        device,
        constants::DEVPROP_NUTHID_GUID,
        constants::DEVPROP_NUTHID_KEY_BACKEND,
    )
    .map_err(|status| ("can't read the backend setting", status))?;

    let username = wdf_device_query_property_string(
        device,
        constants::DEVPROP_NUTHID_GUID,
        constants::DEVPROP_NUTHID_KEY_USERNAME,
    )
    .map_err(|status| ("can't read the username setting", status))?;

    let login = if username.is_empty() {
        None
    } else {
        match password::read() {
            Ok(password) => Some(Login { username, password }),
            Err(err) => {
                warn!(target: EVENT_TARGET, "Can't read the password, continuing without login: {err}");
                None
            }
        }
    };

    Ok(DeviceConfig {
        host,
        port,
        backend,
        login,
        names: Names {
            manufacturer: get_name(device, constants::DEVPROP_NUTHID_KEY_MANUFACTURER),
            product: get_name(device, constants::DEVPROP_NUTHID_KEY_PRODUCT),
            serial_number: get_name(device, constants::DEVPROP_NUTHID_KEY_SERIAL_NUMBER),
        },
    })
}

fn get_name(device: WDFDEVICE, key: u32) -> String {
    wdf_device_query_property_string(device, constants::DEVPROP_NUTHID_GUID, key)
        .unwrap_or_default()
}

fn save_names(device: WDFDEVICE, names: &Names) {
    for (key, name) in [
        (
            constants::DEVPROP_NUTHID_KEY_MANUFACTURER,
            &names.manufacturer,
        ),
        (constants::DEVPROP_NUTHID_KEY_PRODUCT, &names.product),
        (
            constants::DEVPROP_NUTHID_KEY_SERIAL_NUMBER,
            &names.serial_number,
        ),
    ] {
        if let Err(status) =
            wdf_device_assign_property_string(device, constants::DEVPROP_NUTHID_GUID, key, name)
        {
            warn!("Failed to save the names: {status:#x}");
        }
    }
}

extern "C" fn evt_device_d0_entry(
    device: WDFDEVICE,
    previous_state: WDF_POWER_DEVICE_STATE,
) -> NTSTATUS {
    debug!("Device powering up from state {previous_state}");
    let context = unsafe { DeviceContext::from_object(device as WDFOBJECT) };
    context.hid_device.power_changed();
    STATUS_SUCCESS
}

extern "C" fn evt_device_d0_exit(
    device: WDFDEVICE,
    target_state: WDF_POWER_DEVICE_STATE,
) -> NTSTATUS {
    debug!("Device powering down to state {target_state}");
    let context = unsafe { DeviceContext::from_object(device as WDFOBJECT) };
    context.hid_device.power_changed();
    STATUS_SUCCESS
}

extern "C" fn evt_driver_device_add(
    _driver: WDFDRIVER,
    device_init: *mut WDFDEVICE_INIT,
) -> NTSTATUS {
    debug!("EvtDriverDeviceAdd Entered!");

    match add_device(device_init) {
        Ok(()) => STATUS_SUCCESS,
        Err((reason, status)) => {
            error!(target: EVENT_TARGET, "Failed to start, {reason}: {status:#x}");
            status
        }
    }
}

fn add_device(device_init: *mut WDFDEVICE_INIT) -> Result<(), StartError> {
    let mut attributes = DeviceContext::get_object_attributes();

    unsafe {
        call_unsafe_wdf_function_binding!(WdfFdoInitSetFilter, device_init);
    }

    let mut power_callbacks = WDF_PNPPOWER_EVENT_CALLBACKS {
        Size: size_of::<WDF_PNPPOWER_EVENT_CALLBACKS>() as ULONG,
        EvtDeviceD0Entry: Some(evt_device_d0_entry),
        EvtDeviceD0Exit: Some(evt_device_d0_exit),
        ..Default::default()
    };
    unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceInitSetPnpPowerEventCallbacks,
            device_init,
            &mut power_callbacks,
        );
    }

    debug!("Creating device");
    let device = wdf_device_create(device_init, &mut attributes)
        .map_err(|status| ("can't create the device", status))?;

    DeviceContext::init(device as WDFOBJECT, None);

    debug!("Getting device config");
    let device_config = get_device_config(device)?;
    info!(
        target: EVENT_TARGET,
        "Starting {VERSION} ({COMMIT}) with backend {}, {}:{}", device_config.backend, device_config.host, device_config.port
    );

    debug!("Creating default queue");
    create_default_queue(device).map_err(|status| ("can't create the queue", status))?;

    debug!("Build hid descriptors");
    let hid_device = nut_hid_device::from_config(device_config)
        .map_err(|_| ("unknown backend", STATUS_NOT_SUPPORTED))?;
    let hid_data = hid_device.data().read().unwrap();

    let hid_report_desc = &hid_data.report_descriptor;

    let hid_device_desc = HID_DESCRIPTOR {
        bLength: 0x09,
        bDescriptorType: 0x21,
        bcdHID: 0x0100,
        bCountry: 0x00,
        bNumDescriptors: 0x01,
        DescriptorList: [_HID_DESCRIPTOR__HID_DESCRIPTOR_DESC_LIST {
            bReportType: 0x22,
            wReportLength: hid_report_desc.len() as ::core::ffi::c_ushort,
        }],
        ..HID_DESCRIPTOR::default()
    };

    let hid_device_attr = HID_DEVICE_ATTRIBUTES {
        Size: size_of::<HID_DEVICE_ATTRIBUTES>() as u32,
        VendorID: hid_data.vendor_id,
        ProductID: hid_data.product_id,
        VersionNumber: hid_data.version,
        ..HID_DEVICE_ATTRIBUTES::default()
    };
    drop(hid_data);

    let worker = Worker::new(hid_device.clone(), WdfDevice(device));

    debug!(
        "Creating device context for: {:#?}, {:#?}",
        hid_device_desc, hid_device_attr
    );
    let context = DeviceContext {
        hid_device: hid_device,
        hid_device_desc: hid_device_desc,
        hid_device_attr: hid_device_attr,
        worker: worker,
    };

    DeviceContext::init(device as WDFOBJECT, Some(context));

    Ok(())
}

extern "C" fn evt_driver_unload(_driver: WDFDRIVER) {
    info!("Driver Exit Complete!");
}

#[unsafe(export_name = "DriverEntry")]
pub unsafe extern "system" fn driver_entry(
    driver: PDRIVER_OBJECT,
    registry_path: PCUNICODE_STRING,
) -> NTSTATUS {
    logger::WdkLogger::init();

    info!("Starting NUT HID Driver");

    let mut driver_config = WDF_DRIVER_CONFIG {
        Size: core::mem::size_of::<WDF_DRIVER_CONFIG>() as ULONG,
        EvtDriverDeviceAdd: Some(evt_driver_device_add),
        EvtDriverUnload: Some(evt_driver_unload),
        ..WDF_DRIVER_CONFIG::default()
    };

    let registry_path_rust = unsafe {
        // SAFETY: This dereference is safe since `registry_path` is:
        //         * provided by `DriverEntry` and is never null
        //         * a valid pointer to a `UNICODE_STRING`
        unicode_string_to_rust(*registry_path)
    };

    debug!("Registry Parameter Key: {registry_path_rust}");

    let status;
    unsafe {
        // SAFETY: This is safe because:
        //         1. `driver` is provided by `DriverEntry` and is never null
        //         2. `registry_path` is provided by `DriverEntry` and is never null
        //         3. `driver_attributes` is allowed to be null
        //         4. `driver_config` is a valid pointer to a valid `WDF_DRIVER_CONFIG`
        //         5. `driver_handle_output` is expected to be null
        status = call_unsafe_wdf_function_binding!(
            WdfDriverCreate,
            driver,
            registry_path,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut driver_config,
            WDF_NO_HANDLE.cast::<WDFDRIVER>(),
        );
    }

    debug!("Driver Status: {status}");

    status
}

extern "C" fn evt_io_device_control(
    queue: WDFQUEUE,
    request: WDFREQUEST,
    _output_buffer_length: usize,
    _input_buffer_length: usize,
    io_control_code: ULONG,
) {
    let device;
    unsafe {
        device = call_unsafe_wdf_function_binding!(WdfIoQueueGetDevice, queue);
    }

    // SAFETY: The queue is a child of the device, and WDF waits for its callbacks to return
    //         before destroying the device
    let device_context = unsafe { DeviceContext::from_object(device.cast()) };
    let mut request = WdfRequest(request);

    match io_control_code {
        IOCTL_HID_READ_REPORT | IOCTL_HID_WRITE_REPORT => {
            device_context.worker.send(io_control_code, request);
        }
        _ => match evt_io_device_control_internal(&mut request, io_control_code, device_context) {
            Ok(()) => request.complete(STATUS_SUCCESS),
            Err(e) => request.complete(e),
        },
    }
}

fn get_report(input: &[u8]) -> Result<(u8, &[u8]), NTSTATUS> {
    let (report_id, report) = input.split_first().ok_or(STATUS_INVALID_BUFFER_SIZE)?;
    Ok((*report_id, report))
}

fn get_string_id(input: &[u8]) -> Result<(u32, u32), NTSTATUS> {
    let value = input.first_chunk().ok_or(STATUS_INVALID_BUFFER_SIZE)?;
    let value = u32::from_ne_bytes(*value);

    let string_id = value & 0xffff;
    let language_id = (value >> 16) & 0xffff;
    Ok((string_id, language_id))
}

fn request_copy_from_bytes(request: &mut WdfRequest, data: &[u8]) -> Result<(), NTSTATUS> {
    request
        .output()?
        .get_mut(..data.len())
        .ok_or(STATUS_INVALID_BUFFER_SIZE)?
        .copy_from_slice(data);
    request.set_information(data.len());
    Ok(())
}

fn request_copy_from_struct<T>(request: &mut WdfRequest, data: &T) -> Result<(), NTSTATUS> {
    let data = unsafe { slice::from_raw_parts(data as *const T as *const u8, size_of::<T>()) };
    request_copy_from_bytes(request, data)
}

fn request_copy_from_string(request: &mut WdfRequest, data: &str) -> Result<(), NTSTATUS> {
    let encoded = data
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_ne_bytes)
        .collect::<Vec<_>>();
    request_copy_from_bytes(request, &encoded)
}

fn get_string(request: &mut WdfRequest, data: &DeviceData) -> Result<(), NTSTATUS> {
    let (string_id, _) = get_string_id(request.input()?)?;

    debug!("get_string {string_id}");

    let value;
    match string_id {
        HID_STRING_ID_IMANUFACTURER => {
            value = &data.manufacturer;
        }
        HID_STRING_ID_IPRODUCT => {
            value = &data.product;
        }
        HID_STRING_ID_ISERIALNUMBER => {
            value = &data.serial_number;
        }
        _ => return Err(STATUS_NOT_IMPLEMENTED),
    }

    request_copy_from_string(request, value)
}

fn get_indexed_string(request: &mut WdfRequest, data: &DeviceData) -> Result<(), NTSTATUS> {
    let (string_id, _) = get_string_id(request.input()?)?;

    debug!("get_indexed_string {string_id}");

    let strings = &data.strings;
    let data = strings
        .get(&(string_id as u8))
        .ok_or(STATUS_INVALID_PARAMETER)?;

    request_copy_from_string(request, data)
}

// Read a pending report from device
fn read_report(request: &mut WdfRequest, device: &dyn Device) -> Result<(), NTSTATUS> {
    match device.read() {
        Some((report_id, report)) => {
            debug!("read_report -> {report_id}");
            copy_report_to_output(request, report_id, &report)?;

            /* for now just update the reports */
            let reports = &mut device.data().write().unwrap().reports;
            reports.remove(&report_id);
            reports.insert(report_id, report);

            Ok(())
        }
        None => {
            debug!("read_report -> None");
            Err(STATUS_NOT_IMPLEMENTED)
        }
    }
}

fn write_report(_request: &mut WdfRequest, _device: &dyn Device) -> Result<(), NTSTATUS> {
    debug!("write_report");

    Err(STATUS_NOT_IMPLEMENTED)
}

fn copy_report_to_output(
    request: &mut WdfRequest,
    report_id: u8,
    report: &[u8],
) -> Result<(), NTSTATUS> {
    request_copy_from_bytes(request, &[&[report_id], report].concat())
}

fn get_report_internal(request: &mut WdfRequest, device_data: &DeviceData) -> Result<(), NTSTATUS> {
    let (report_id, _) = get_report(request.input()?)?;

    debug!("get_report_internal {report_id}");

    let reports = &device_data.reports;
    let data = reports.get(&report_id).ok_or(STATUS_INVALID_PARAMETER)?;

    copy_report_to_output(request, report_id, data)?;

    Ok(())
}

fn get_feature(request: &mut WdfRequest, device_data: &DeviceData) -> Result<(), NTSTATUS> {
    debug!("get_feature");
    get_report_internal(request, device_data)
}

fn get_input_report(request: &mut WdfRequest, device_data: &DeviceData) -> Result<(), NTSTATUS> {
    debug!("get_feature");
    get_report_internal(request, device_data)
}

fn set_report_internal(
    request: &mut WdfRequest,
    device_data: &mut DeviceData,
) -> Result<(), NTSTATUS> {
    let (report_id, report) = get_report(request.input()?)?;

    debug!("set_report_internal {report_id}");

    let reports = &mut device_data.reports;
    reports.remove(&report_id);
    reports.insert(report_id, report.to_vec());

    Ok(())
}

fn set_output_report(
    request: &mut WdfRequest,
    device_data: &mut DeviceData,
) -> Result<(), NTSTATUS> {
    debug!("set_output_report");
    set_report_internal(request, device_data)
}

fn set_feature(request: &mut WdfRequest, device_data: &mut DeviceData) -> Result<(), NTSTATUS> {
    debug!("set_feature");
    set_report_internal(request, device_data)
}

fn evt_io_device_control_internal(
    request: &mut WdfRequest,
    io_control_code: ULONG,
    device_context: &DeviceContext,
) -> Result<(), NTSTATUS> {
    debug!("io device control {io_control_code}");

    match io_control_code {
        IOCTL_HID_GET_DEVICE_DESCRIPTOR => {
            request_copy_from_struct(request, &device_context.hid_device_desc)?;
        }
        IOCTL_HID_GET_DEVICE_ATTRIBUTES => {
            request_copy_from_struct(request, &device_context.hid_device_attr)?;
        }
        _ => {
            evt_io_device_control_device(request, io_control_code, &*device_context.hid_device)?;
        }
    }
    Ok(())
}

fn evt_io_device_control_device(
    request: &mut WdfRequest,
    io_control_code: ULONG,
    device: &dyn Device,
) -> Result<(), NTSTATUS> {
    debug!("io device control {io_control_code}");

    match io_control_code {
        IOCTL_HID_GET_REPORT_DESCRIPTOR => {
            request_copy_from_bytes(request, &device.data().read().unwrap().report_descriptor)?;
        }
        IOCTL_HID_GET_STRING => {
            get_string(request, &device.data().read().unwrap())?;
        }
        IOCTL_HID_GET_INDEXED_STRING => {
            get_indexed_string(request, &device.data().read().unwrap())?;
        }
        IOCTL_HID_READ_REPORT => {
            read_report(request, device)?;
        }
        IOCTL_HID_WRITE_REPORT => {
            write_report(request, device)?;
        }
        IOCTL_UMDF_HID_GET_FEATURE => {
            get_feature(request, &device.data().read().unwrap())?;
        }
        IOCTL_UMDF_HID_SET_FEATURE => {
            set_feature(request, &mut device.data().write().unwrap())?;
        }
        IOCTL_UMDF_HID_GET_INPUT_REPORT => {
            get_input_report(request, &mut device.data().read().unwrap())?;
        }
        IOCTL_UMDF_HID_SET_OUTPUT_REPORT => {
            set_output_report(request, &mut device.data().write().unwrap())?;
        }
        _ => {
            warn!("Unsupported control");
            return Err(STATUS_NOT_IMPLEMENTED);
        }
    }
    Ok(())
}

fn create_default_queue(device: WDFDEVICE) -> Result<WDFQUEUE, NTSTATUS> {
    let mut config = wdf_io_queue_config_init_default_queue(
        _WDF_IO_QUEUE_DISPATCH_TYPE::WdfIoQueueDispatchParallel,
    );
    let mut queue: WDFQUEUE = WDF_NO_HANDLE.cast();

    config.EvtIoDeviceControl = Some(evt_io_device_control);

    let status;
    unsafe {
        // SAFETY: This is safe because:
        //         1. `driver` is provided by `DriverEntry` and is never null
        //         2. `registry_path` is provided by `DriverEntry` and is never null
        //         3. `driver_attributes` is allowed to be null
        //         4. `driver_config` is a valid pointer to a valid `WDF_DRIVER_CONFIG`
        //         5. `driver_handle_output` is expected to be null
        status = call_unsafe_wdf_function_binding!(
            WdfIoQueueCreate,
            device,
            &mut config,
            WDF_NO_OBJECT_ATTRIBUTES,
            &mut queue,
        );
        if NT_ERROR(status) {
            warn!("Failed to create queue {status}");
            return Err(status);
        }
        assert!(!queue.is_null());
    }

    return Ok(queue);
}
