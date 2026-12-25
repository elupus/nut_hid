use std::ffi::CStr;
use std::slice;
use std::{ffi::c_void, ptr};

use log::{debug, warn};
use wdk_sys::{
    _WDF_EXECUTION_LEVEL::WdfExecutionLevelInheritFromParent,
    _WDF_SYNCHRONIZATION_SCOPE::WdfSynchronizationScopeInheritFromParent, NT_SUCCESS, NTSTATUS,
    ULONG, WDF_OBJECT_ATTRIBUTES, WDF_OBJECT_CONTEXT_TYPE_INFO, WDFDEVICE, WDFOBJECT, WDFREQUEST,
    call_unsafe_wdf_function_binding,
};
use wdk_sys::{
    DEVPROP_TYPE_STRING, DEVPROP_TYPE_UINT32, DEVPROPKEY, DEVPROPTYPE, GUID,
    PLUGPLAY_PROPERTY_PERSISTENT, STATUS_BAD_DATA, STATUS_BUFFER_TOO_SMALL, STATUS_SUCCESS,
    STATUS_UNSUCCESSFUL, WDF_DEVICE_PROPERTY_DATA,
};

use crate::backports::from_utf16le_lossy;
use std::mem::ManuallyDrop;

pub fn wdf_object_attributes_init() -> WDF_OBJECT_ATTRIBUTES {
    WDF_OBJECT_ATTRIBUTES {
        Size: core::mem::size_of::<WDF_OBJECT_ATTRIBUTES>() as ULONG,
        ExecutionLevel: WdfExecutionLevelInheritFromParent,
        SynchronizationScope: WdfSynchronizationScopeInheritFromParent,
        ..WDF_OBJECT_ATTRIBUTES::default()
    }
}

pub fn wdf_object_attributes_init_context_type(
    context_type: &'static WDF_OBJECT_CONTEXT_TYPE_INFO,
) -> WDF_OBJECT_ATTRIBUTES {
    let mut attributes = wdf_object_attributes_init();
    if context_type.UniqueType.is_null() {
        attributes.ContextTypeInfo = context_type
    } else {
        attributes.ContextTypeInfo = context_type.UniqueType
    }
    attributes
}

pub struct WdfContextTypeInfo(WDF_OBJECT_CONTEXT_TYPE_INFO);

unsafe impl Sync for WdfContextTypeInfo {}

impl WdfContextTypeInfo {
    pub const fn new<T: WdfContext>(name: &'static CStr) -> Self {
        Self(WDF_OBJECT_CONTEXT_TYPE_INFO {
            Size: core::mem::size_of::<WDF_OBJECT_CONTEXT_TYPE_INFO>() as ULONG,
            ContextName: name.as_ptr(),
            ContextSize: core::mem::size_of::<Option<T>>(),
            UniqueType: std::ptr::null(),
            EvtDriverGetUniqueContextType: None,
        })
    }

    pub const fn get(&'static self) -> &'static WDF_OBJECT_CONTEXT_TYPE_INFO {
        &self.0
    }
}

pub trait WdfContext: Sized + Send + Sync {
    unsafe extern "C" fn destroy(object: WDFOBJECT) {
        debug!("Destroy context!");
        unsafe {
            let ptr = Self::get_raw(object);
            drop(ptr.read());
        }
    }

    fn get_type_info() -> &'static WDF_OBJECT_CONTEXT_TYPE_INFO;

    fn get_object_attributes() -> WDF_OBJECT_ATTRIBUTES {
        let mut attributes = wdf_object_attributes_init_context_type(Self::get_type_info());
        attributes.EvtDestroyCallback = Some(Self::destroy);
        attributes
    }

    fn get_raw(object: WDFOBJECT) -> *mut Option<Self> {
        let context_ptr: *mut c_void;
        unsafe {
            context_ptr = call_unsafe_wdf_function_binding!(
                WdfObjectGetTypedContextWorker,
                object,
                Self::get_type_info()
            );
        }
        assert!(!context_ptr.is_null());
        context_ptr as *mut Option<Self>
    }

    /// # Safety
    /// The object must not be destroyed while the returned reference is in use.
    unsafe fn from_object<'a>(object: WDFOBJECT) -> &'a Self {
        let context = unsafe { &*Self::get_raw(object) };
        context.as_ref().expect("Object was never initialized")
    }

    fn init(object: WDFOBJECT, data: Option<Self>) {
        let ptr = Self::get_raw(object);
        unsafe {
            ptr.write(data);
        }
    }
}

pub struct WdfRequest(pub WDFREQUEST);

impl WdfRequest {
    pub fn input(&self) -> Result<&[u8], NTSTATUS> {
        let mut buffer: *mut c_void = ptr::null_mut();
        let mut len: usize = 0;
        unsafe {
            let status = call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveInputBuffer,
                self.0,
                1,
                &mut buffer,
                &mut len
            );
            if !NT_SUCCESS(status) {
                warn!("Failed to get input buffer {status:#x}");
                return Err(status);
            }
            Ok(slice::from_raw_parts(buffer as *const u8, len))
        }
    }

    pub fn output(&mut self) -> Result<&mut [u8], NTSTATUS> {
        let mut buffer: *mut c_void = ptr::null_mut();
        let mut len: usize = 0;
        unsafe {
            let status = call_unsafe_wdf_function_binding!(
                WdfRequestRetrieveOutputBuffer,
                self.0,
                1,
                &mut buffer,
                &mut len
            );
            if !NT_SUCCESS(status) {
                warn!("Failed to get output buffer {status:#x}");
                return Err(status);
            }
            Ok(slice::from_raw_parts_mut(buffer as *mut u8, len))
        }
    }

    pub fn set_information(&mut self, len: usize) {
        unsafe {
            call_unsafe_wdf_function_binding!(WdfRequestSetInformation, self.0, len as u64);
        }
    }

    pub fn complete(self, status: NTSTATUS) {
        let request = ManuallyDrop::new(self);
        unsafe { call_unsafe_wdf_function_binding!(WdfRequestComplete, request.0, status) }
    }
}

impl Drop for WdfRequest {
    fn drop(&mut self) {
        warn!("Request dropped without being completed");
        unsafe {
            call_unsafe_wdf_function_binding!(WdfRequestComplete, self.0, STATUS_UNSUCCESSFUL)
        }
    }
}

unsafe impl Send for WdfRequest {}
unsafe impl Sync for WdfRequest {}

pub fn wdf_device_query_property_ex(
    device: WDFDEVICE,
    device_property_data: &mut WDF_DEVICE_PROPERTY_DATA,
) -> Result<(Vec<u8>, DEVPROPTYPE), NTSTATUS> {
    let mut size: ULONG = 0;
    let mut property_type: DEVPROPTYPE = 0;
    unsafe {
        let status = call_unsafe_wdf_function_binding!(
            WdfDeviceQueryPropertyEx,
            device,
            device_property_data,
            0,
            ptr::null_mut(),
            &mut size,
            &mut property_type,
        );
        if status != STATUS_BUFFER_TOO_SMALL {
            warn!(
                "Failed to get property {:?} -> {}",
                device_property_data, status
            );
            return Err(status);
        }
    }

    let mut data = Vec::<u8>::with_capacity(size as usize);
    let uninit = data.spare_capacity_mut();

    unsafe {
        let status = call_unsafe_wdf_function_binding!(
            WdfDeviceQueryPropertyEx,
            device,
            device_property_data,
            size,
            uninit.as_mut_ptr() as *mut c_void,
            &mut size,
            &mut property_type,
        );
        if status != STATUS_SUCCESS {
            warn!(
                "Failed to get property {:?} -> {}",
                device_property_data, status
            );
            return Err(status);
        }
        data.set_len(size as usize);
    }

    Ok((data, property_type))
}

fn wdf_device_query_property_data(
    device: *mut wdk_sys::WDFDEVICE__,
    fmtid: wdk_sys::GUID,
    pid: u32,
) -> Result<(Vec<u8>, u32), NTSTATUS> {
    let device_property_key = DEVPROPKEY { fmtid, pid };
    let mut device_property_data = WDF_DEVICE_PROPERTY_DATA {
        Size: size_of::<WDF_DEVICE_PROPERTY_DATA>() as ULONG,
        PropertyKey: &device_property_key,
        Lcid: 0, /*LOCALE_NEUTRAL*/
        Flags: 0,
        ..Default::default()
    };
    let (data, property_type) = wdf_device_query_property_ex(device, &mut device_property_data)?;
    Ok((data, property_type))
}

pub fn wdf_device_query_property_string(
    device: WDFDEVICE,
    fmtid: GUID,
    pid: u32,
) -> Result<String, NTSTATUS> {
    let (data, property_type) = wdf_device_query_property_data(device, fmtid, pid)?;
    if property_type != DEVPROP_TYPE_STRING {
        warn!("Unexpected device property type: {property_type}");
        return Err(STATUS_BAD_DATA);
    }

    let result = from_utf16le_lossy(&data);

    match result.split_once(char::from(0)) {
        Some((result, _)) => {
            return Ok(result.to_string());
        }
        None => {
            warn!("Unexpected device property data: {result}");
            return Err(STATUS_BAD_DATA);
        }
    }
}

pub fn wdf_device_query_property_u32(
    device: WDFDEVICE,
    fmtid: GUID,
    pid: u32,
) -> Result<u32, NTSTATUS> {
    let (data, property_type) = wdf_device_query_property_data(device, fmtid, pid)?;
    if property_type != DEVPROP_TYPE_UINT32 {
        warn!("Unexpected device property type: {property_type}");
        return Err(STATUS_BAD_DATA);
    }

    let value: [u8; 4] = data.try_into().map_err(|_| STATUS_BAD_DATA)?;
    Ok(u32::from_ne_bytes(value))
}

/// Set a property that is kept after a restart
pub fn wdf_device_assign_property_string(
    device: WDFDEVICE,
    fmtid: GUID,
    pid: u32,
    value: &str,
) -> Result<(), NTSTATUS> {
    let device_property_key = DEVPROPKEY { fmtid, pid };
    let mut device_property_data = WDF_DEVICE_PROPERTY_DATA {
        Size: size_of::<WDF_DEVICE_PROPERTY_DATA>() as ULONG,
        PropertyKey: &device_property_key,
        Lcid: 0, /*LOCALE_NEUTRAL*/
        Flags: PLUGPLAY_PROPERTY_PERSISTENT,
        ..Default::default()
    };
    let mut data: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let status = unsafe {
        call_unsafe_wdf_function_binding!(
            WdfDeviceAssignProperty,
            device,
            &mut device_property_data,
            DEVPROP_TYPE_STRING,
            size_of_val(data.as_slice()) as ULONG,
            data.as_mut_ptr().cast(),
        )
    };
    if !NT_SUCCESS(status) {
        return Err(status);
    }
    Ok(())
}

/// A device for use on another thread, which must stop before the device is deleted
pub struct WdfDevice(pub WDFDEVICE);

// SAFETY: WDF allows calls from any thread
unsafe impl Send for WdfDevice {}

impl WdfDevice {
    pub fn get(&self) -> WDFDEVICE {
        self.0
    }
}
