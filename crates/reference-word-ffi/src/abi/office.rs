//! All Word calls here are synchronous and confined to the hosting STA.

use super::inspect::Object;
use crate::{InspectionError as Failure, document::Automation};
use reference_word::Blocked;
use std::cell::Cell;
use windows::Win32::{
    Foundation::{RPC_E_DISCONNECTED, S_FALSE, S_OK, SysAllocStringLen},
    System::{
        Com::{
            DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, IDispatch,
        },
        Ole::{DISPID_NEWENUM, IEnumVARIANT},
        Variant::{VARIANT, VT_BOOL, VT_DISPATCH},
    },
};
use windows_core::{IUnknown, Interface};

pub(super) type Target = crate::document::Target<Object>;

impl Target {
    pub(super) fn capture(app: &IDispatch) -> Result<Self, Blocked> {
        Self::open(Object(app.clone()))
    }
}

fn string(value: &str) -> Result<VARIANT, Failure> {
    let wide: Vec<_> = value.encode_utf16().collect();
    if wide.len() > u32::MAX as usize {
        return Err(Failure::InvalidValue);
    }
    // SAFETY: SysAllocStringLen copies the bounded slice; the VARIANT
    // takes ownership and frees the BSTR after this call.
    let bstr = unsafe { SysAllocStringLen(Some(&wide)) };
    if bstr.len() != wide.len() {
        return Err(Failure::InvalidValue);
    }
    Ok(bstr.into())
}

fn boolean(value: VARIANT) -> Result<bool, Failure> {
    if value.vt() != VT_BOOL {
        return Err(Failure::InvalidValue);
    }
    Ok(bool::try_from(&value)?)
}

impl Object {
    fn write(
        &self,
        live: &Cell<bool>,
        key: &'static str,
        flags: DISPATCH_FLAGS,
        args: &mut [VARIANT],
    ) -> Result<VARIANT, Failure> {
        let id = self.member(key)?;
        // GetIDsOfNames can pump the STA and disconnect this add-in.
        // No further host call is permitted before invoking the resolved ID.
        if !live.get() {
            return Err(Failure::Automation(RPC_E_DISCONNECTED.0));
        }
        let result = self.invoke(id, flags, args)?;
        if !live.get() {
            return Err(Failure::Automation(RPC_E_DISCONNECTED.0));
        }
        Ok(result)
    }
}

impl Automation for Object {
    fn text(&self, key: &'static str) -> Result<String, Failure> {
        self.string(key)
    }
    fn item(&self, index: u32) -> Result<Self, Failure> {
        let i = i32::try_from(index).map_err(|_| Failure::InvalidValue)?;
        let value = self.invoke(
            self.member("Item")?,
            DISPATCH_PROPERTYGET | DISPATCH_METHOD,
            &mut [i.into()],
        )?;
        Ok(Self(IDispatch::try_from(&value)?))
    }

    fn stories(&self) -> Result<Vec<Self>, Failure> {
        // StoryRanges.Item uses sparse WdStoryType keys, not 1..Count.
        let enum_value = self.invoke(DISPID_NEWENUM, DISPATCH_PROPERTYGET, &mut [])?;
        let enumerator = IUnknown::try_from(&enum_value)?.cast::<IEnumVARIANT>()?;
        let mut stories = vec![];
        loop {
            let mut block = [VARIANT::default()];
            let mut fetched = 0;
            // SAFETY: A single initialized slot and the fetched count stay
            // writable until Next returns. AddRef before dropping the slot.
            let status = unsafe { enumerator.Next(&mut block, &mut fetched) };
            if status == S_FALSE && fetched == 0 {
                break;
            }
            status.ok()?;
            if status != S_OK || fetched != 1 || stories.len() >= 17 {
                return Err(Failure::InvalidValue);
            }
            stories.push(Self(IDispatch::try_from(&block[0])?));
        }
        Ok(stories)
    }

    fn next_story(&self) -> Result<Option<Self>, Failure> {
        let value = self.property("NextStoryRange")?;
        if value.vt() != VT_DISPATCH {
            return Err(Failure::InvalidValue);
        }
        // SAFETY: Only the VT_DISPATCH arm is read. A null dispatch is
        // Word's Nothing. Clone the interface while the VARIANT is live.
        let dispatch = unsafe { &value.Anonymous.Anonymous.Anonymous.pdispVal };
        Ok(dispatch.as_ref().cloned().map(Self))
    }

    fn inside(&self, info: i32) -> Result<bool, Failure> {
        boolean(self.invoke(
            self.member("Information")?,
            DISPATCH_PROPERTYGET,
            &mut [info.into()],
        )?)
    }

    fn add_source(&self, xml: &str, live: &Cell<bool>) -> Result<(), Failure> {
        self.write(live, "Add", DISPATCH_METHOD, &mut [string(xml)?])?;
        Ok(())
    }

    fn delete_source(&self, live: &Cell<bool>) -> Result<(), Failure> {
        self.write(live, "Delete", DISPATCH_METHOD, &mut [])?;
        Ok(())
    }

    fn add_field(
        &self,
        range: &Self,
        kind: i32,
        text: &str,
        live: &Cell<bool>,
    ) -> Result<Self, Failure> {
        let value = self.write(
            live,
            "Add",
            DISPATCH_METHOD,
            &mut [
                range.0.clone().into(),
                kind.into(),
                string(text)?,
                false.into(),
            ],
        )?;
        Ok(Self(IDispatch::try_from(&value)?))
    }

    fn update(&self, live: &Cell<bool>) -> Result<(), Failure> {
        if !boolean(self.write(live, "Update", DISPATCH_METHOD, &mut [])?)? {
            return Err(Failure::InvalidValue);
        }
        Ok(())
    }

    fn set_text(&self, text: &str, live: &Cell<bool>) -> Result<(), Failure> {
        self.write(live, "Text", DISPATCH_PROPERTYPUT, &mut [string(text)?])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Variant::VT_BSTR;

    #[test]
    fn word_values_require_exact_automation_types() -> Result<(), Failure> {
        assert!(boolean(VARIANT::from(true))?);
        assert_eq!(boolean(VARIANT::from(-1i32)), Err(Failure::InvalidValue));
        assert_eq!(boolean(VARIANT::default()), Err(Failure::InvalidValue));
        for expected in ["", "a\0b", "Book \u{1f4da}"] {
            let value = string(expected)?;
            assert_eq!(value.vt(), VT_BSTR);
            // SAFETY: The checked BSTR remains owned by this live VARIANT.
            let actual = unsafe { &value.Anonymous.Anonymous.Anonymous.bstrVal };
            assert_eq!(actual.to_string(), expected);
        }
        Ok(())
    }
}
