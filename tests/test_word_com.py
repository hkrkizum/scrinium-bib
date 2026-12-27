"""Exercise the exported DLL directly, without Word, registration, or UI."""

import ctypes as c
import sys
from contextlib import ExitStack
from functools import partial
from pathlib import Path
from uuid import UUID
from xml.etree import ElementTree as ET

CLSID = "9C0E254A-1DC3-4F77-93CE-F73B1BB0765D"
FACTORY = "00000001-0000-0000-C000-000000000046"
UNKNOWN = "00000000-0000-0000-C000-000000000046"
DISPATCH = "00020400-0000-0000-C000-000000000046"
LIFECYCLE = "B65AD801-ABAF-11D0-BB8B-00A0C90F2744"
RIBBON = "000C0396-0000-0000-C000-000000000046"

# Four-byte alignment for GUIDs. HRESULT and DISPID remain 32-bit on Win64.
GUID = c.c_uint32 * 4
PTR = c.c_void_p
OUT = c.POINTER(PTR)
REFIID = c.POINTER(GUID)


def guid(value):
    return GUID.from_buffer_copy(UUID(value).bytes_le)


def check(actual, expected, operation):
    if actual != expected:
        raise AssertionError(f"{operation}: expected {expected!r}, got {actual!r}")


def method(obj, slot, *args, result=c.c_int32):
    table = c.cast(obj, c.POINTER(OUT))[0]
    prototype = c.WINFUNCTYPE(result, PTR, *args)
    return partial(prototype(table[slot]), obj)


def acquire(owner, create, iid, *args):
    obj = PTR()
    check(create(*args, c.byref(guid(iid)), c.byref(obj)), 0, iid)
    if not obj.value:
        raise AssertionError(f"Null COM interface for {iid}")
    owner.callback(method(obj, 2, result=c.c_uint32))  # IUnknown::Release
    return obj


def custom_ui(ribbon, host):
    ole = c.WinDLL("oleaut32.dll")
    ole.SysAllocString.argtypes, ole.SysAllocString.restype = [c.c_wchar_p], PTR
    ole.SysFreeString.argtypes, ole.SysFreeString.restype = [PTR], None
    ole.SysStringLen.argtypes, ole.SysStringLen.restype = [PTR], c.c_uint32
    output = PTR()
    source = ole.SysAllocString(host)
    if not source:
        raise MemoryError("SysAllocString")
    try:
        check(method(ribbon, 7, PTR, OUT)(source, c.byref(output)), 0, "GetCustomUI")
        return c.wstring_at(output, ole.SysStringLen(output)) if output.value else ""
    finally:
        ole.SysFreeString(output)
        ole.SysFreeString(source)


def check_callback(dispatch, name, status, dispid):
    lookup = method(
        dispatch,
        5,
        REFIID,
        c.POINTER(c.c_wchar_p),
        c.c_uint32,
        c.c_uint32,
        c.POINTER(c.c_int32),
    )
    names = (c.c_wchar_p * 1)(name)
    output = c.c_int32()
    hr = lookup(c.byref(GUID()), names, 1, 0, c.byref(output))
    check(hr & 0xFFFFFFFF, status, f"GetIDsOfNames({name})")
    check(output.value, dispid, "DISPID")


def main(path):
    dll = c.WinDLL(str(Path(path).resolve(strict=True)))
    factory = dll.DllGetClassObject
    factory.argtypes, factory.restype = [REFIID, REFIID, OUT], c.c_int32
    unload = dll.DllCanUnloadNow
    unload.argtypes, unload.restype = [], c.c_int32
    check(unload(), 0, "initial unload")
    with ExitStack() as refs:
        with ExitStack() as factories:
            cls = acquire(factories, factory, FACTORY, c.byref(guid(CLSID)))
            check(unload(), 1, "live factory")
            create = method(cls, 3, PTR, REFIID, OUT)
            obj = acquire(refs, create, UNKNOWN, None)
        check(unload(), 1, "live object after factory release")
        query = method(obj, 0, REFIID, OUT)
        acquire(refs, query, LIFECYCLE)
        dispatch = acquire(refs, query, DISPATCH)
        ribbon = acquire(refs, query, RIBBON)
        check(custom_ui(ribbon, "Microsoft.Excel.Workbook"), "", "non-Word ribbon")
        root = ET.fromstring(custom_ui(ribbon, "Microsoft.Word.Document"))
        path = "./r:ribbon/r:tabs/r:tab/r:group/r:button"
        buttons = root.findall(
            path, {"r": "http://schemas.microsoft.com/office/2006/01/customui"}
        )
        commands = [
            "ScriniumDiagnose",
            "ScriniumInsert",
            "ScriniumBibliography",
            "ScriniumRefresh",
            "ScriniumCorrect",
            "ScriniumEdit",
            "ScriniumPdf",
        ]
        check(
            sorted(b.get("onAction") for b in buttons), sorted(commands), "Word ribbon"
        )
        for i, name in enumerate(commands, 101):
            check_callback(dispatch, name, 0, i)
        check_callback(dispatch, "UnknownAction", 0x80020006, -1)
    check(unload(), 1, "retain DLL for possible weak references")
    print("Word COM DLL activation, ribbon and dispatch checks passed.")


if __name__ == "__main__":
    main(sys.argv[1])
