; Package the exact, verified cargo-dist executable. Never elevate.
Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "x64.nsh"
!include "WordFunc.nsh"
!define PRODUCT "Scrinium Bib"
!define APP "scrinium-bib.exe"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\Scrinium Bib"
!define DEST "$LOCALAPPDATA\Programs\Scrinium Bib"
!define MENU "$SMPROGRAMS\Scrinium Bib.lnk"
!define MUI_ICON "assets/scrinium-bib.ico"
!define MUI_UNICON "assets/scrinium-bib.ico"

Name "${PRODUCT}"
OutFile "target/distrib/scrinium-bib-x86_64-pc-windows-gnu-setup.exe"
VIProductVersion "${PRODUCT_VERSION}"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "Scrinium Bib Setup"
VIAddVersionKey "LegalCopyright" "Scrinium Bib contributors"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Japanese"

Var FreshInstall

Function .onInit
    ${IfNot} ${RunningX64}
        MessageBox MB_ICONSTOP|MB_OK "64-bit Windows is required." /SD IDOK
        Abort
    ${EndIf}
    SetRegView 64
    ; Compare only the numeric core. A release must replace its RC build.
    ReadRegStr $0 HKCU "${ARP}" "NumericVersion"
    ${If} $0 == ""
        ClearErrors
        EnumRegValue $1 HKCU "${ARP}" 0
        IfErrors +2
        Goto conflict
        EnumRegKey $1 HKCU "${ARP}" 0
        StrCmp $1 "" +2
        Goto conflict
        StrCpy $FreshInstall "yes"
        IfFileExists "${DEST}\${APP}" conflict
        IfFileExists "${DEST}\uninstall.exe" conflict
        IfFileExists "${MENU}" conflict
        Return
conflict:
        MessageBox MB_ICONSTOP|MB_OK "A file already exists at the installation location." /SD IDOK
        Abort
    ${EndIf}
    ${VersionCompare} "$0" "${PRODUCT_VERSION}" $1
    ${If} $1 == 1
        MessageBox MB_ICONSTOP|MB_OK "A newer Scrinium Bib version is installed." /SD IDOK
        Abort
    ${EndIf}
FunctionEnd

Section "Application"
    SetShellVarContext current
    SetRegView 64
    ; Stage beside the app and replace atomically. A locked app stays intact.
    ClearErrors
    SetOutPath "${DEST}"
    IfErrors failed
    GetTempFileName $0 "${DEST}"
    IfErrors failed
    File "/oname=$0" "target/dist-stage/scrinium-bib.exe"
    IfErrors cleanup
    System::Call 'kernel32::MoveFileExW(w r0, w "${DEST}\${APP}", i 1) i .r1'
    StrCmp $1 0 cleanup
    ClearErrors
    WriteUninstaller "${DEST}\uninstall.exe"
    IfErrors rollback
    CreateShortcut "${MENU}" "${DEST}\${APP}"
    IfErrors rollback
    WriteRegStr HKCU "${ARP}" "DisplayName" "${PRODUCT}"
    WriteRegStr HKCU "${ARP}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${ARP}" "NumericVersion" "${PRODUCT_VERSION}"
    WriteRegStr HKCU "${ARP}" "Publisher" "Scrinium Bib contributors"
    WriteRegStr HKCU "${ARP}" "InstallLocation" "${DEST}"
    WriteRegStr HKCU "${ARP}" "DisplayIcon" "${DEST}\${APP}"
    WriteRegStr HKCU "${ARP}" "UninstallString" '"${DEST}\uninstall.exe"'
    WriteRegStr HKCU "${ARP}" "QuietUninstallString" '"${DEST}\uninstall.exe" /S'
    WriteRegDWORD HKCU "${ARP}" "NoModify" 1
    WriteRegDWORD HKCU "${ARP}" "NoRepair" 1
    IfErrors rollback
    Goto done
rollback:
    ; Only undo a new installation. Never erase an existing installation.
    ${If} $FreshInstall == "yes"
        Delete "${MENU}"
        DeleteRegKey HKCU "${ARP}"
        Delete "${DEST}\uninstall.exe"
        Delete "${DEST}\${APP}"
    ${EndIf}
    Goto failed
cleanup:
    Delete "$0"
failed:
    MessageBox MB_ICONSTOP|MB_OK "Close Scrinium Bib and retry installation." /SD IDOK
    SetErrorLevel 1
    Abort
done:
SectionEnd

Section "Uninstall"
    SetShellVarContext current
    SetRegView 64
    Delete "${DEST}\${APP}"
    IfFileExists "${DEST}\${APP}" 0 remove
    MessageBox MB_ICONSTOP|MB_OK "Close Scrinium Bib and retry removal." /SD IDOK
    SetErrorLevel 1
    Abort
remove:
    Delete "${MENU}"
    DeleteRegKey HKCU "${ARP}"
    Delete "${DEST}\uninstall.exe"
    ; Remove the directory only if empty. Never recurse into user data.
    RMDir "${DEST}"
SectionEnd
