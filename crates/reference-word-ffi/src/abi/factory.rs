use super::{Addin, Probe, SERVER, Server};
use std::{ffi::c_void, ptr::null_mut};
use windows::Win32::{
    Foundation::{
        CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, E_UNEXPECTED, S_FALSE, S_OK,
    },
    System::Com::{IClassFactory, IClassFactory_Impl},
};
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

pub(super) const CLSID: GUID = GUID::from_u128(0x9c0e254a_1dc3_4f77_93ce_f73b1bb0765d);

#[implement(IClassFactory, Agile = false)]
struct Factory<'a> {
    server: &'a Server,
}

impl IClassFactory_Impl for Factory_Impl<'_> {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        output: *mut *mut c_void,
    ) -> Result<()> {
        if output.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: IClassFactory callers provide one writable output slot.
        unsafe { output.write(null_mut()) };
        if iid.is_null() {
            return Err(E_POINTER.into());
        }
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let instance: IUnknown = Addin {
            probe: Probe::default(),
            bridge: Default::default(),
            _server: self.server,
        }
        .into();
        // SAFETY: COM provides a valid IID and out pointer. QueryInterface
        // gives the caller its own reference on success.
        unsafe { instance.query(iid, output) }.ok()
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if self.server.lock(lock.as_bool()) {
            Ok(())
        } else {
            Err(E_UNEXPECTED.into())
        }
    }
}

/// Supplies the class factory for Scrinium's diagnostic add-in.
///
/// # Safety
/// Non-null input pointers must refer to readable GUIDs. A non-null output
/// must refer to a distinct writable interface slot owned by the caller.
// SAFETY: The DLL defines exactly one DllGetClassObject with the COM ABI.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    output: *mut *mut c_void,
) -> HRESULT {
    if output.is_null() {
        return E_POINTER;
    }
    // SAFETY: The caller provided an output slot. Clear it before any failure.
    unsafe { output.write(null_mut()) };
    if class.is_null() || iid.is_null() {
        return E_POINTER;
    }
    // SAFETY: A non-null class pointer refers to a caller-owned GUID.
    if unsafe { *class } != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IUnknown = Factory { server: &SERVER }.into();
    // SAFETY: Both parameters are valid for this call. QueryInterface adds
    // a reference for the caller, then the temporary IUnknown is dropped.
    let status = unsafe { factory.query(iid, output) };
    if status.is_ok() {
        SERVER.publish();
    }
    status
}

/// Keep the DLL loaded until host exit once a COM interface has escaped.
// SAFETY: The DLL defines exactly one DllCanUnloadNow with the COM ABI.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if SERVER.can_unload() { S_OK } else { S_FALSE }
}
