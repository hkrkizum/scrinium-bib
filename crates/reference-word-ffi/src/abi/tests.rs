use super::{
    IDTExtensibility2, IRibbonExtensibility,
    factory::{CLSID, DllCanUnloadNow, DllGetClassObject},
};
use std::ptr::{null, null_mut};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_NOINTERFACE, E_POINTER, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{IClassFactory, IDispatch};
use windows_core::{BSTR, GUID, Interface, Result};

#[test]
fn com_activation_and_office_interfaces_round_trip() -> Result<()> {
    assert_eq!(DllCanUnloadNow(), S_OK);
    let mut output = null_mut();
    assert_eq!(
        // SAFETY: Output is writable. The server must reject null input.
        unsafe { DllGetClassObject(null(), &IClassFactory::IID, &mut output) },
        E_POINTER
    );
    assert!(output.is_null());
    assert_eq!(
        // SAFETY: The unknown class ID and the output slot are valid.
        unsafe { DllGetClassObject(&GUID::zeroed(), &IClassFactory::IID, &mut output) },
        CLASS_E_CLASSNOTAVAILABLE
    );
    assert!(output.is_null());
    assert_eq!(
        // SAFETY: Both GUIDs and the output slot live throughout the call.
        unsafe { DllGetClassObject(&CLSID, &GUID::zeroed(), &mut output) },
        E_NOINTERFACE
    );
    assert!(output.is_null());
    // SAFETY: Both GUIDs and the output slot live throughout the call.
    unsafe { DllGetClassObject(&CLSID, &IClassFactory::IID, &mut output) }.ok()?;
    assert!(!output.is_null());
    // SAFETY: The server returned an owned IClassFactory on success.
    let factory = unsafe { IClassFactory::from_raw(output) };
    assert_eq!(DllCanUnloadNow(), S_FALSE);
    // SAFETY: The supplied outer object is live. Aggregation must fail.
    let aggregated = unsafe { factory.CreateInstance::<_, windows_core::IUnknown>(&factory) };
    assert_eq!(
        aggregated.err().map(|e| e.code()),
        Some(CLASS_E_NOAGGREGATION)
    );
    // SAFETY: The active class factory owns this balanced pair of locks.
    unsafe {
        factory.LockServer(true)?;
        factory.LockServer(false)?;
    }
    // SAFETY: This calls our in-process factory without aggregation.
    let dispatch: IDispatch = unsafe { factory.CreateInstance(None) }?;
    let lifecycle = dispatch.cast::<IDTExtensibility2>()?;
    let ribbon = dispatch.cast::<IRibbonExtensibility>()?;
    let mut xml = BSTR::new();
    let id = BSTR::from("Microsoft.Word.Document");
    // SAFETY: The borrowed BSTR and the output slot outlive the call.
    unsafe { ribbon.get_custom_ui(id.as_ptr(), &mut xml) }.ok()?;
    assert!(xml.to_string().contains("ScriniumDiagnose"));
    let mut other = BSTR::new();
    let excel = BSTR::from("Microsoft.Excel.Workbook");
    // SAFETY: A separate output slot receives the empty BSTR.
    unsafe { ribbon.get_custom_ui(excel.as_ptr(), &mut other) }.ok()?;
    assert!(other.is_empty());
    // SAFETY: The live in-process dispatch object stands in for the host.
    // No Office state is dereferenced or retained by this diagnostic.
    unsafe {
        let mut custom = null_mut();
        lifecycle
            .on_connection(dispatch.as_raw(), 1, dispatch.as_raw(), &mut custom)
            .ok()?;
        lifecycle.on_startup_complete(&mut custom).ok()?;
        lifecycle.on_add_ins_update(&mut custom).ok()?;
        invoke_connected(&dispatch)?;
        lifecycle.on_begin_shutdown(&mut custom).ok()?;
        lifecycle.on_disconnection(0, &mut custom).ok()?;
    }
    check_callback(&dispatch)?;
    let weak = dispatch.downgrade()?;
    drop((dispatch, lifecycle, factory));
    assert_eq!(DllCanUnloadNow(), S_FALSE);
    drop(ribbon);
    assert!(weak.upgrade().is_none());
    assert_eq!(DllCanUnloadNow(), S_FALSE);
    Ok(())
}

fn check_callback(dispatch: &IDispatch) -> Result<()> {
    use windows::Win32::{
        Foundation::{DISP_E_BADPARAMCOUNT, DISP_E_TYPEMISMATCH, DISP_E_UNKNOWNNAME, E_UNEXPECTED},
        System::{
            Com::{DISPATCH_METHOD, DISPPARAMS},
            Variant::VARIANT,
        },
    };
    use windows_core::w;

    let iid = GUID::zeroed();
    let mut id = 0;
    // SAFETY: The static name is valid but not published by the add-in.
    let unknown = unsafe { dispatch.GetIDsOfNames(&iid, &w!("InsertCitation"), 1, 0, &mut id) };
    assert_eq!(unknown.err().map(|e| e.code()), Some(DISP_E_UNKNOWNNAME));
    assert_eq!(id, -1);
    // SAFETY: The single name is static UTF-16 and the out slot is writable.
    unsafe { dispatch.GetIDsOfNames(&iid, &w!("ScriniumDiagnose"), 1, 0, &mut id) }?;
    assert_eq!(id, 101);
    let mut params = DISPPARAMS::default();
    // SAFETY: The block is empty and valid. No optional outputs requested.
    let result =
        unsafe { dispatch.Invoke(id, &iid, 0, DISPATCH_METHOD, &params, None, None, None) };
    assert_eq!(result.err().map(|e| e.code()), Some(DISP_E_BADPARAMCOUNT));
    let mut invalid = VARIANT::default();
    params.rgvarg = &mut invalid;
    params.cArgs = 1;
    let mut bad_arg = u32::MAX;
    // SAFETY: The VT_EMPTY input and the error index slot outlive the call.
    let result = unsafe {
        dispatch.Invoke(
            id,
            &iid,
            0,
            DISPATCH_METHOD,
            &params,
            None,
            None,
            Some(&mut bad_arg),
        )
    };
    assert_eq!(result.err().map(|e| e.code()), Some(DISP_E_TYPEMISMATCH));
    assert_eq!(bad_arg, 0);
    let mut control = VARIANT::from(dispatch.clone());
    params.rgvarg = &mut control;
    // SAFETY: A single owned IDispatch variant lives through the call.
    // Disconnection must suppress the dialog.
    let result =
        unsafe { dispatch.Invoke(id, &iid, 0, DISPATCH_METHOD, &params, None, None, None) };
    assert_eq!(result.err().map(|e| e.code()), Some(E_UNEXPECTED));
    Ok(())
}

fn invoke_connected(dispatch: &IDispatch) -> Result<()> {
    use windows::Win32::System::{
        Com::{DISPATCH_METHOD, DISPPARAMS},
        Variant::{VARIANT, VT_EMPTY},
    };
    let mut control = VARIANT::from(dispatch.clone());
    let params = DISPPARAMS {
        cArgs: 1,
        rgvarg: &mut control,
        ..Default::default()
    };
    let mut result = VARIANT::default();
    // SAFETY: The control, empty output and parameters live through the call.
    unsafe {
        dispatch.Invoke(
            101,
            &GUID::zeroed(),
            0,
            DISPATCH_METHOD,
            &params,
            Some(&mut result),
            None,
            None,
        )
    }?;
    // SAFETY: A successful Invoke initialized the output variant.
    assert_eq!(unsafe { result.Anonymous.Anonymous.vt }, VT_EMPTY);
    Ok(())
}
