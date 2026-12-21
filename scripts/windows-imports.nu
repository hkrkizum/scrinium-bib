# Return the unexpected names from a normalized PE import table.
export def unexpected-dlls [imports: list<string>, --library]: nothing -> list<string> {
    # Keep the import list explicit so a new redistributable cannot slip into a release.
    let system = [
        advapi32.dll
        bcryptprimitives.dll
        combase.dll
        comctl32.dll
        d2d1.dll
        d3d11.dll
        dcomp.dll
        dwmapi.dll
        dwrite.dll
        dxgi.dll
        gdi32.dll
        gdiplus.dll
        icuuc.dll
        imm32.dll
        kernel32.dll
        ktmw32.dll
        msvcrt.dll
        ntdll.dll
        ole32.dll
        oleaut32.dll
        propsys.dll
        rpcrt4.dll
        shell32.dll
        uiautomationcore.dll
        user32.dll
        userenv.dll
        winmm.dll
        ws2_32.dll
    ]
    # The desktop catalog uses TLS with the Windows root certificate store.
    let tls = if $library {
        [bcrypt.dll crypt32.dll ncrypt.dll secur32.dll]
    } else {
        []
    }
    $imports | where $it not-in $system and $it not-in $tls and $it !~ '^api-ms-win-.*\.dll$'
}
