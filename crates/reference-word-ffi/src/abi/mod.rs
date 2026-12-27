//! COM boundary. The Office host owns all incoming pointers for the duration
//! of each call. Retained interfaces stay on the same STA.

use crate::probe::{self, Probe, Server};
use std::{ffi::c_void, sync::LazyLock};
use windows::Win32::{
    Foundation::{E_OUTOFMEMORY, E_POINTER, S_OK, SysAllocStringLen},
    System::Com::{IDispatch, IDispatch_Impl, IDispatch_Vtbl, SAFEARRAY},
};
use windows_core::{BSTR, HRESULT, implement, interface};

mod bridge;
mod dispatch;
mod factory;
pub(crate) mod inspect;
mod office;
pub(crate) mod pipe;

#[cfg(test)]
mod tests;

static SERVER: LazyLock<Server> = LazyLock::new(Server::default);

// SAFETY: Office Extensibility 5.3 IDTExtensibility2 inherits IDispatch.
// Methods follow type-library order. Modes are 32-bit enums and custom is
// an in/out SAFEARRAY**. No references are adopted.
#[interface("B65AD801-ABAF-11D0-BB8B-00A0C90F2744")]
unsafe trait IDTExtensibility2: IDispatch {
    fn on_connection(
        &self,
        application: *mut c_void,
        mode: i32,
        addin: *mut c_void,
        custom: *mut *mut SAFEARRAY,
    ) -> HRESULT;
    fn on_disconnection(&self, mode: i32, custom: *mut *mut SAFEARRAY) -> HRESULT;
    fn on_add_ins_update(&self, custom: *mut *mut SAFEARRAY) -> HRESULT;
    fn on_startup_complete(&self, custom: *mut *mut SAFEARRAY) -> HRESULT;
    fn on_begin_shutdown(&self, custom: *mut *mut SAFEARRAY) -> HRESULT;
}

// SAFETY: Office IRibbonExtensibility extends IDispatch with one method
// accepting a borrowed BSTR and an out BSTR owned by the caller on success.
#[interface("000C0396-0000-0000-C000-000000000046")]
unsafe trait IRibbonExtensibility: IDispatch {
    fn get_custom_ui(&self, id: *const u16, output: *mut BSTR) -> HRESULT;
}

#[implement(IDTExtensibility2, IRibbonExtensibility, Agile = false)]
struct Addin<'a> {
    probe: Probe,
    bridge: bridge::Bridge,
    _server: &'a Server,
}

impl IDTExtensibility2_Impl for Addin_Impl<'_> {
    unsafe fn on_connection(
        &self,
        application: *mut c_void,
        _: i32,
        _: *mut c_void,
        _: *mut *mut SAFEARRAY,
    ) -> HRESULT {
        use windows_core::Interface;
        // SAFETY: OnConnection supplies a borrowed application IDispatch.
        // AddRef before returning and release on this STA at disconnection.
        let Some(app) = (unsafe { IDispatch::from_raw_borrowed(&application) }) else {
            return E_POINTER;
        };
        self.bridge.connect(app.clone());
        self.probe.connect();
        S_OK
    }

    unsafe fn on_disconnection(&self, _: i32, _: *mut *mut SAFEARRAY) -> HRESULT {
        self.probe.disconnect();
        self.bridge.disconnect();
        S_OK
    }

    unsafe fn on_add_ins_update(&self, _: *mut *mut SAFEARRAY) -> HRESULT {
        S_OK
    }

    unsafe fn on_startup_complete(&self, _: *mut *mut SAFEARRAY) -> HRESULT {
        S_OK
    }

    unsafe fn on_begin_shutdown(&self, _: *mut *mut SAFEARRAY) -> HRESULT {
        self.probe.disconnect();
        self.bridge.disconnect();
        S_OK
    }
}

impl IRibbonExtensibility_Impl for Addin_Impl<'_> {
    unsafe fn get_custom_ui(&self, id: *const u16, output: *mut BSTR) -> HRESULT {
        if output.is_null() {
            return E_POINTER;
        }
        // SAFETY: The host provides an uninitialized writable BSTR slot.
        unsafe { output.write(BSTR::new()) };
        if id.is_null() {
            return E_POINTER;
        }
        // SAFETY: BSTR is transparent over *const u16. Borrow the BSTR for
        // this call only, including its length prefix. Never free it here.
        let id = unsafe { &*std::ptr::from_ref(&id).cast::<BSTR>() };
        let xml = probe::ribbon(&id.to_string());
        if !xml.is_empty() {
            let chars: Vec<_> = xml.encode_utf16().collect();
            // SAFETY: This is a small static XML resource with a valid UTF-16
            // buffer. SysAllocStringLen copies it into a separate allocation.
            let result = unsafe { SysAllocStringLen(Some(&chars)) };
            if result.is_empty() {
                return E_OUTOFMEMORY;
            }
            // SAFETY: The empty output above has no allocation. Transfer this
            // BSTR to Office, which will release it with SysFreeString.
            unsafe { output.write(result) };
        }
        S_OK
    }
}
