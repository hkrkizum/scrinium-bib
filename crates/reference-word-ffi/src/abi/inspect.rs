//! Read-only, argument-free Automation calls on one synchronous STA.

use crate::{InspectionError as Failure, inspection::Reading};
use windows::Win32::{
    Foundation::{MK_E_UNAVAILABLE, RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER},
    System::{
        Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, DISPATCH_PROPERTYGET,
            DISPPARAMS, IDispatch,
        },
        Ole::GetActiveObject,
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

struct Object(IDispatch);

impl Object {
    fn property(&self, key: &'static str) -> Result<VARIANT, Failure> {
        let name = HSTRING::from(key);
        let iid = GUID::zeroed();
        let mut id = 0;
        let mut value = VARIANT::default();
        // SAFETY: The one NUL-terminated property name, reserved IID and writable
        // ID slot live through this synchronous lookup on the original STA.
        unsafe {
            self.0
                .GetIDsOfNames(&iid, &PCWSTR(name.as_ptr()), 1, LCID, &mut id)
        }?;
        // SAFETY: This is an argument-free property get with a valid empty
        // DISPPARAMS. VARIANT owns and clears the returned value on drop.
        unsafe {
            self.0.Invoke(
                id,
                &iid,
                LCID,
                DISPATCH_PROPERTYGET,
                &DISPPARAMS::default(),
                Some(&mut value),
                None,
                None,
            )
        }?;
        Ok(value)
    }

    fn child(&self, key: &'static str) -> Result<Self, Failure> {
        // The conversion checks VT_DISPATCH and AddRefs before VariantClear.
        Ok(Self(IDispatch::try_from(&self.property(key)?)?))
    }

    fn integer(&self, key: &'static str) -> Result<i32, Failure> {
        let value = self.property(key)?;
        check_type(&value, VT_I4)?;
        Ok(i32::try_from(&value)?)
    }

    fn position(&self, key: &'static str) -> Result<u32, Failure> {
        self.integer(key)?
            .try_into()
            .map_err(|_| Failure::InvalidValue)
    }

    fn flag(&self, key: &'static str) -> Result<bool, Failure> {
        let value = self.property(key)?;
        check_type(&value, VT_BOOL)?;
        Ok(bool::try_from(&value)?)
    }

    fn name(&self) -> Result<String, Failure> {
        let value = self.property("Name")?;
        check_type(&value, VT_BSTR)?;
        // SAFETY: VT_BSTR selects the bstrVal arm. Copy its text while the
        // VARIANT still owns the BSTR. Never take ownership of the field.
        Ok(unsafe { value.Anonymous.Anonymous.Anonymous.bstrVal.to_string() })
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
    if app.child("Documents")?.position("Count")? == 0 {
        return Err(Failure::NoDocument);
    }
    let doc = app.child("ActiveDocument")?;
    let selection = app.child("Selection")?;
    doc.same_instance(&selection.child("Document")?)?;
    let reading = Reading {
        name: show_name.then(|| doc.name()).transpose()?,
        start: selection.position("Start")?,
        end: selection.position("End")?,
        story: selection.integer("StoryType")?,
        read_only: doc.flag("ReadOnly")?,
        protected: doc.integer("ProtectionType")? != -1,
        tracking: doc.flag("TrackRevisions")?,
        revisions: doc.child("Revisions")?.position("Count")?,
        fields: doc.child("Fields")?.position("Count")?,
        controls: doc.child("ContentControls")?.position("Count")?,
    };
    let current = app.child("Selection")?;
    doc.same_instance(&app.child("ActiveDocument")?)?;
    doc.same_instance(&current.child("Document")?)?;
    if reading.end < reading.start
        || reading.start != current.position("Start")?
        || reading.end != current.position("End")?
        || reading.story != current.integer("StoryType")?
    {
        return Err(Failure::Changed);
    }
    Ok(reading)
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
