//! Office calls the two add-in interfaces by vtable. Only the Ribbon
//! onAction callback is exposed by name to Automation, without a type library.

use super::{Addin_Impl, probe};
use windows::Win32::{
    Foundation::{
        DISP_E_BADPARAMCOUNT, DISP_E_MEMBERNOTFOUND, DISP_E_NONAMEDARGS, DISP_E_TYPEMISMATCH,
        DISP_E_UNKNOWNINTERFACE, DISP_E_UNKNOWNNAME, E_NOTIMPL, E_POINTER, E_UNEXPECTED,
    },
    System::{
        Com::{
            DISPATCH_FLAGS, DISPATCH_METHOD, DISPPARAMS, EXCEPINFO, IDispatch, IDispatch_Impl,
            ITypeInfo,
        },
        Variant::VARIANT,
    },
};
use windows_core::{GUID, PCWSTR, Result};

unsafe fn check_iid(iid: *const GUID) -> Result<()> {
    // SAFETY: Automation provides a GUID pointer. Reject missing input.
    let value = unsafe { iid.as_ref() }.ok_or(E_POINTER)?;
    if *value != GUID::zeroed() {
        return Err(DISP_E_UNKNOWNINTERFACE.into());
    }
    Ok(())
}

impl IDispatch_Impl for Addin_Impl<'_> {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }

    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }

    fn GetIDsOfNames(
        &self,
        iid: *const GUID,
        names: *const PCWSTR,
        count: u32,
        _: u32,
        ids: *mut i32,
    ) -> Result<()> {
        // SAFETY: IDispatch forwards a borrowed reserved IID.
        unsafe { check_iid(iid) }?;
        if ids.is_null() || names.is_null() {
            return Err(E_POINTER.into());
        }
        if count == 0 {
            return Err(DISP_E_UNKNOWNNAME.into());
        }
        // SAFETY: IDispatch provides one output slot per name. Initialize
        // every slot, including unsupported named arguments, on failure.
        unsafe { ids.write_bytes(0xff, count as usize) };
        if count != 1 {
            return Err(DISP_E_UNKNOWNNAME.into());
        }
        // SAFETY: The input contains one pointer to a NUL-terminated name.
        let name = unsafe { *names };
        if name.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: The name remains valid until this method returns.
        let name = unsafe { name.to_string() }.map_err(|_| DISP_E_UNKNOWNNAME)?;
        let id = probe::callback(&name).ok_or(DISP_E_UNKNOWNNAME)?;
        // SAFETY: A writable output slot was verified above.
        unsafe { ids.write(id) };
        Ok(())
    }

    fn Invoke(
        &self,
        id: i32,
        iid: *const GUID,
        _: u32,
        flags: DISPATCH_FLAGS,
        params: *const DISPPARAMS,
        result: *mut VARIANT,
        _: *mut EXCEPINFO,
        arg_error: *mut u32,
    ) -> Result<()> {
        // SAFETY: IDispatch forwards a borrowed reserved IID.
        unsafe { check_iid(iid) }?;
        if !probe::supported(id) || !flags.contains(DISPATCH_METHOD) {
            return Err(DISP_E_MEMBERNOTFOUND.into());
        }
        // SAFETY: The caller provides a DISPPARAMS block for this call.
        let params = unsafe { params.as_ref() }.ok_or(E_POINTER)?;
        if params.cNamedArgs != 0 {
            return Err(DISP_E_NONAMEDARGS.into());
        }
        if params.cArgs != 1 {
            return Err(DISP_E_BADPARAMCOUNT.into());
        }
        // SAFETY: The block has one input VARIANT owned by Office.
        let control = unsafe { params.rgvarg.as_ref() }.ok_or(E_POINTER)?;
        if IDispatch::try_from(control).is_err() {
            if !arg_error.is_null() {
                // SAFETY: The optional output slot identifies the first argument.
                unsafe { arg_error.write(0) };
            }
            return Err(DISP_E_TYPEMISMATCH.into());
        }
        if !self.probe.connected() {
            return Err(E_UNEXPECTED.into());
        }
        if !result.is_null() {
            // SAFETY: The optional out VARIANT is writable. The callback returns void.
            unsafe { result.write(VARIANT::default()) };
        }
        if id == probe::DIAGNOSE {
            return show_diagnostic();
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.bridge.command(id)))
            .map_err(|_| E_UNEXPECTED.into())
    }
}

#[cfg(test)]
fn show_diagnostic() -> Result<()> {
    Ok(())
}

#[cfg(not(test))]
fn show_diagnostic() -> Result<()> {
    use windows::Win32::{
        Foundation::E_FAIL,
        UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW},
    };
    use windows_core::w;
    let message = w!(
        "Word COM \u{30a2}\u{30c9}\u{30a4}\u{30f3}\u{306e}\u{63a5}\u{7d9a}\u{3068}\u{30ea}\u{30dc}\u{30f3}\u{306e}\u{547c}\u{3073}\u{51fa}\u{3057}\u{3092}\u{78ba}\u{8a8d}\u{3057}\u{307e}\u{3057}\u{305f}\u{3002}\u{6587}\u{66f8}\u{306f}\u{5909}\u{66f4}\u{3057}\u{3066}\u{3044}\u{307e}\u{305b}\u{3093}\u{3002}"
    );
    // SAFETY: Both strings are static, NUL-terminated UTF-16. No Word
    // handles or borrowed arguments are passed to the modal dialog.
    let answer = unsafe { MessageBoxW(None, message, w!("Scrinium"), MB_OK | MB_ICONINFORMATION) };
    if answer.0 == 0 {
        return Err(E_FAIL.into());
    }
    Ok(())
}
