; Package the exact, verified cargo-dist executable. Never elevate.
Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "x64.nsh"
!include "WordFunc.nsh"
!include "FileFunc.nsh"
!include "Sections.nsh"
!define PRODUCT "Scrinium Bib"
!define APP "scrinium-bib.exe"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\Scrinium Bib"
!define MENU "$SMPROGRAMS\Scrinium Bib.lnk"
!define SETTINGS "$APPDATA\Scrinium"
!define MUI_ICON "assets/scrinium-bib.ico"
!define MUI_UNICON "assets/scrinium-bib.ico"

Name "${PRODUCT}"
InstallDir "$LOCALAPPDATA\Programs\Scrinium Bib"
InstallDirRegKey HKCU "${ARP}" "InstallLocation"
OutFile "target/distrib/scrinium-bib-x86_64-pc-windows-gnu-setup.exe"
VIProductVersion "${PRODUCT_VERSION}"
VIAddVersionKey "ProductName" "${PRODUCT}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "Scrinium Bib Setup"
VIAddVersionKey "LegalCopyright" "Scrinium Bib contributors"

!insertmacro MUI_PAGE_WELCOME
!define MUI_LICENSEPAGE_CHECKBOX
!insertmacro MUI_PAGE_LICENSE "LICENSE"
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckDestination
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_COMPONENTSPAGE_TEXT_TOP "$(un.DataPolicy)"
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Japanese"

LangString ChangeLocation ${LANG_ENGLISH} "To change the install folder, uninstall Scrinium Bib first. Keep your settings when prompted."
LangString ChangeLocation ${LANG_JAPANESE} "場所を変えるには，先に設定を残したまま Scrinium Bib をアンインストールしてください。"
LangString Conflict ${LANG_ENGLISH} "This location is unavailable or already contains a conflicting file. Choose a different folder."
LangString Conflict ${LANG_JAPANESE} "この場所は使えないか，同名のファイルがあります。別のフォルダーを選んでください。"
LangString un.DataPolicy ${LANG_ENGLISH} "Libraries, PDFs, projects, styles and backups are always kept. Removing preferences affects all copies for this user, including the ZIP version."
LangString un.DataPolicy ${LANG_JAPANESE} "ライブラリ，PDF，原稿，スタイル，バックアップは残ります。設定の削除は，このユーザーの ZIP 版にも影響します。"
LangString un.Settings ${LANG_ENGLISH} "Also remove preferences, shortcuts and recent library history"
LangString un.Settings ${LANG_JAPANESE} "アプリ設定，ショートカットキー，最近開いたライブラリの履歴も削除する"
LangString un.SettingsError ${LANG_ENGLISH} "Scrinium Bib was uninstalled, but some preferences could not be removed."
LangString un.SettingsError ${LANG_JAPANESE} "アプリを削除しましたが，一部の設定は削除できませんでした。"

Var PreviousDir
Var CreatedFolder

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
        IfFileExists "${MENU}" conflict
        Return
    ${EndIf}
    ${VersionCompare} "$0" "${PRODUCT_VERSION}" $1
    ${If} $1 == 1
        MessageBox MB_ICONSTOP|MB_OK "A newer Scrinium Bib version is installed." /SD IDOK
        Abort
    ${EndIf}
    ReadRegStr $PreviousDir HKCU "${ARP}" "InstallLocation"
    StrCmp $PreviousDir "" conflict
    Return
conflict:
    MessageBox MB_ICONSTOP|MB_OK "An existing shortcut or registration conflicts with setup." /SD IDOK
    Abort
FunctionEnd

Function CheckDestination
    ; Run after interactive selection and again for silent /D= installations.
    ${GetRoot} "$INSTDIR" $0
    StrCmp $0 "" conflict
    GetFullPathName $1 "$INSTDIR"
    StrCmp $1 "" conflict
    StrCmp $1 "$0\" conflict
    StrCpy $INSTDIR $1
    ${If} $PreviousDir != ""
        ${If} $INSTDIR != $PreviousDir
            MessageBox MB_ICONSTOP|MB_OK "$(ChangeLocation)" /SD IDOK
            Abort
        ${EndIf}
    ${Else}
        IfFileExists "$INSTDIR\${APP}" conflict
        IfFileExists "$INSTDIR\uninstall.exe" conflict
    ${EndIf}
    Return
conflict:
    MessageBox MB_ICONSTOP|MB_OK "$(Conflict)" /SD IDOK
    Abort
FunctionEnd

Section "Application"
    SetShellVarContext current
    SetRegView 64
    Call CheckDestination
    StrCpy $CreatedFolder 0
    ${If} $PreviousDir == ""
        IfFileExists "$INSTDIR\*.*" +2
        StrCpy $CreatedFolder 1
    ${Else}
        ; Older installers did not record who created the directory.
        ReadRegDWORD $CreatedFolder HKCU "${ARP}" "CreatedFolder"
    ${EndIf}
    ; Stage beside the app and replace atomically. A locked app stays intact.
    ClearErrors
    SetOutPath "$INSTDIR"
    IfErrors failed
    GetTempFileName $0 "$INSTDIR"
    IfErrors failed
    File "/oname=$0" "target/dist-stage/scrinium-bib.exe"
    IfErrors cleanup
    StrCpy $1 "$INSTDIR\${APP}"
    StrCpy $2 0
    ${If} $PreviousDir != ""
        StrCpy $2 1
    ${EndIf}
    System::Call 'kernel32::MoveFileExW(w r0, w r1, i r2) i .r1'
    StrCmp $1 0 cleanup
    ClearErrors
    WriteUninstaller "$INSTDIR\uninstall.exe"
    IfErrors rollback
    CreateShortcut "${MENU}" "$INSTDIR\${APP}"
    IfErrors rollback
    WriteRegStr HKCU "${ARP}" "DisplayName" "${PRODUCT}"
    WriteRegStr HKCU "${ARP}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${ARP}" "NumericVersion" "${PRODUCT_VERSION}"
    WriteRegStr HKCU "${ARP}" "Publisher" "Scrinium Bib contributors"
    WriteRegStr HKCU "${ARP}" "InstallLocation" "$INSTDIR"
    WriteRegDWORD HKCU "${ARP}" "CreatedFolder" $CreatedFolder
    WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\${APP}"
    WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${ARP}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${ARP}" "NoModify" 1
    WriteRegDWORD HKCU "${ARP}" "NoRepair" 1
    IfErrors rollback
    Goto done
rollback:
    ; Only undo a new installation. Never erase an existing installation.
    ${If} $PreviousDir == ""
        Delete "${MENU}"
        DeleteRegKey HKCU "${ARP}"
        Delete "$INSTDIR\uninstall.exe"
        Delete "$INSTDIR\${APP}"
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

Section "un.Scrinium Bib"
    SectionIn RO
    SetShellVarContext current
    SetRegView 64
    ; A moved or stale uninstaller must never remove a different installation.
    ReadRegStr $0 HKCU "${ARP}" "InstallLocation"
    ${If} $0 == ""
    ${OrIf} $0 != $INSTDIR
        MessageBox MB_ICONSTOP|MB_OK "Run the registered Scrinium Bib uninstaller." /SD IDOK
        SetErrorLevel 1
        Abort
    ${EndIf}
    Delete "$INSTDIR\${APP}"
    IfFileExists "$INSTDIR\${APP}" 0 remove
    MessageBox MB_ICONSTOP|MB_OK "Close Scrinium Bib and retry removal." /SD IDOK
    SetErrorLevel 1
    Abort
remove:
    Delete "${MENU}"
    ReadRegDWORD $CreatedFolder HKCU "${ARP}" "CreatedFolder"
    DeleteRegKey HKCU "${ARP}"
    Delete "$INSTDIR\uninstall.exe"
    ; Never remove a pre-existing directory or recurse into user data.
    ${If} $CreatedFolder == 1
        RMDir "$INSTDIR"
    ${EndIf}
SectionEnd

Section /o "un.$(un.Settings)" Preferences
    ; Never follow SCRINIUM_CONFIG_DIR or paths stored in the settings files.
    StrCmp $APPDATA "" skipped
    StrCpy $0 "${SETTINGS}"
    System::Call 'kernel32::GetFileAttributesW(w r0) i .r1 ?e'
    Pop $2
    ${If} $1 == -1
        StrCmp $2 2 done
        StrCmp $2 3 done
        Goto skipped
    ${EndIf}
    ; FILE_ATTRIBUTE_REPARSE_POINT: do not follow a junction or symlink.
    IntOp $1 $1 & 0x400
    StrCmp $1 0 +2
    Goto skipped
    ClearErrors
    Delete "${SETTINGS}\config.toml"
    Delete "${SETTINGS}\state.toml"
    Delete "${SETTINGS}\shortcuts.toml"
    IfErrors skipped
    Goto done
skipped:
    MessageBox MB_ICONEXCLAMATION|MB_OK "$(un.SettingsError)" /SD IDOK
    SetErrorLevel 1
done:
SectionEnd

Function un.onInit
    ${If} ${Silent}
        ${GetParameters} $0
        ${GetOptions} "$0" "/SETTINGS=" $1
        ${If} $1 == "remove"
            !insertmacro SelectSection ${Preferences}
        ${EndIf}
    ${EndIf}
FunctionEnd
