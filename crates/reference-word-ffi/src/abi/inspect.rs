//! Automation primitives and read-only diagnostics on one synchronous STA.

use crate::{
    InspectionError as Failure,
    inspection::{self, Properties, Reading},
};
use windows::Win32::{
    Foundation::{MK_E_UNAVAILABLE, RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER},
    System::{
        Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, DISPATCH_FLAGS,
            DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, IDispatch,
        },
        Ole::{DISPID_PROPERTYPUT, GetActiveObject},
        Variant::{VARENUM, VARIANT, VT_BOOL, VT_BSTR, VT_I4},
    },
};
use windows_core::{Error, GUID, HSTRING, IUnknown, Interface, PCWSTR};

const WORD: GUID = GUID::from_u128(0x000209ff_0000_0000_c000_000000000046);
const LCID: u32 = 0x0409;

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error.code() {
            RPC_E_CALL_REJECTED | RPC_E_SERVERCALL_RETRYLATER => Self::Busy,
            code => Self::Automation(code.0),
        }
    }
}

#[derive(Clone)]
pub(super) struct Object(pub(super) IDispatch);

impl Object {
    pub(super) fn member(&self, key: &'static str) -> Result<i32, Failure> {
        let name = HSTRING::from(key);
        let iid = GUID::zeroed();
        let mut id = 0;

        // SAFETY: The one NUL-terminated property name, reserved IID and writable
        // ID slot live through this synchronous lookup on the original STA.
        unsafe {
            self.0
                .GetIDsOfNames(&iid, &PCWSTR(name.as_ptr()), 1, LCID, &mut id)
        }?;
        Ok(id)
    }

    pub(super) fn invoke(
        &self,
        id: i32,
        flags: DISPATCH_FLAGS,
        args: &mut [VARIANT],
    ) -> Result<VARIANT, Failure> {
        let mut params = DISPPARAMS::default();
        if !args.is_empty() {
            // IDispatch receives the last positional argument first.
            args.reverse();
            params.cArgs = args.len().try_into().map_err(|_| Failure::InvalidValue)?;
            params.rgvarg = args.as_mut_ptr();
        }
        let mut named = DISPID_PROPERTYPUT;
        if flags == DISPATCH_PROPERTYPUT {
            params.cNamedArgs = 1;
            params.rgdispidNamedArgs = &mut named;
        }
        let mut value = VARIANT::default();
        // SAFETY: Params borrows the owned arguments and named ID only for
        // this synchronous STA call. The result VARIANT clears itself on drop.
        unsafe {
            self.0.Invoke(
                id,
                &GUID::zeroed(),
                LCID,
                flags,
                &params,
                if flags == DISPATCH_PROPERTYPUT {
                    None
                } else {
                    Some(&mut value)
                },
                None,
                None,
            )
        }?;
        Ok(value)
    }

    pub(super) fn property(&self, key: &'static str) -> Result<VARIANT, Failure> {
        self.invoke(self.member(key)?, DISPATCH_PROPERTYGET, &mut [])
    }

    pub(super) fn string(&self, key: &'static str) -> Result<String, Failure> {
        let value = self.property(key)?;
        check_type(&value, VT_BSTR)?;
        // SAFETY: Read the active BSTR arm only while the VARIANT owns it.
        let text = unsafe { &value.Anonymous.Anonymous.Anonymous.bstrVal };
        String::from_utf16(text).map_err(|_| Failure::InvalidValue)
    }
}

impl Properties for Object {
    fn child(&self, key: &'static str) -> Result<Self, Failure> {
        // The conversion checks VT_DISPATCH and AddRefs before VariantClear.
        Ok(Self(IDispatch::try_from(&self.property(key)?)?))
    }

    fn integer(&self, key: &'static str) -> Result<i32, Failure> {
        let value = self.property(key)?;
        check_type(&value, VT_I4)?;
        Ok(i32::try_from(&value)?)
    }

    fn flag(&self, key: &'static str) -> Result<bool, Failure> {
        let value = self.property(key)?;
        check_type(&value, VT_BOOL)?;
        Ok(bool::try_from(&value)?)
    }

    fn name(&self) -> Result<String, Failure> {
        self.string("Name")
    }

    fn same_instance(&self, other: &Self) -> Result<(), Failure> {
        let left = self.0.cast::<IUnknown>()?;
        let right = other.0.cast::<IUnknown>()?;
        if left.as_raw() != right.as_raw() {
            return Err(Failure::Changed);
        }
        Ok(())
    }
}

fn check_type(value: &VARIANT, expected: VARENUM) -> Result<(), Failure> {
    // SAFETY: A VARIANT returned by Automation has an initialized tag.
    // Reject by-ref, VT_EMPTY and coercions before reading any union arm.
    if unsafe { value.Anonymous.Anonymous.vt } != expected {
        return Err(Failure::InvalidValue);
    }
    Ok(())
}

pub(crate) fn read(show_name: bool) -> Result<Reading, Failure> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: The guard is created once after S_OK or S_FALSE, and
            // dropped on this same thread after all Automation values.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: The caller runs synchronously on a single thread. A conflicting
    // pre-existing apartment fails without installing the cleanup guard.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let _apartment = Apartment;
    let mut active = None;
    // SAFETY: Borrow a constant CLSID and one writable IUnknown slot.
    // GetActiveObject never starts Word or opens a document.
    unsafe { GetActiveObject(&WORD, None, &mut active) }.map_err(|error| {
        if error.code() == MK_E_UNAVAILABLE {
            Failure::WordUnavailable
        } else {
            Failure::from(error)
        }
    })?;
    let app = Object(active.ok_or(Failure::WordUnavailable)?.cast()?);
    inspection::inspect(&app, show_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_results_and_wrong_types_are_not_falsy_flags() {
        assert_eq!(
            check_type(&VARIANT::default(), VT_BOOL),
            Err(Failure::InvalidValue)
        );
        assert_eq!(
            check_type(&VARIANT::from(0i32), VT_BOOL),
            Err(Failure::InvalidValue)
        );
        assert_eq!(check_type(&VARIANT::from(false), VT_BOOL), Ok(()));
        assert_eq!(
            Failure::from(Error::from(RPC_E_CALL_REJECTED)),
            Failure::Busy
        );
    }
}
