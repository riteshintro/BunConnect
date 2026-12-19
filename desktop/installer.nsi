; Bun Connect's Windows installer (NSIS 3): build it with scripts/build-installer.ps1.
; Per user, no admin. It installs over a 0.1.x (Tauri) install in place: same folder, same registry
; keys, and the flags both apps' updaters pass to it: /S /UPDATE /R /ARGS <the app's arguments>.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!ifndef VERSION | EXE_PATH | OUTFILE
  !error "Pass /DVERSION=x.y.z /DEXE_PATH=<bun-connect.exe> /DOUTFILE=<setup.exe>"
!endif
!define NAME "Bun Connect"
!define EXE "bun-connect.exe"
!define ID "com.buneco.bunconnect" ; the app's AppUserModelID: Windows shows its notifications by the shortcut with it
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define DIRKEY "Software\BunEco\${NAME}" ; the install folder, where the Tauri installer kept it too

Name "${NAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\${NAME}"
InstallDirRegKey HKCU "${DIRKEY}" ""
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} Setup"
VIAddVersionKey "CompanyName" "BunEco"
VIAddVersionKey "LegalCopyright" "MIT License"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!include MUI2.nsh
!include FileFunc.nsh
!include LogicLib.nsh
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"

!define MUI_ICON "assets\icon.ico"
!define MUI_UNICON "assets\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${NAME}"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Gives a shortcut the app's id (from Tauri's NSIS template, MIT/Apache-2.0).
!macro SetLnkAppUserModelId shortcut
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${shortcut}", ${STGM_READWRITE})'
      ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
      ${If} $2 P<> 0
        System::Call 'Oleaut32::SysAllocString(w "${ID}") p.r3'
        System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r4'
        System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_BSTR},,&i${NSIS_PTR_SIZE} $3)p.r5'
        ${IPropertyStore::SetValue} $2 '($4,$5)'
        System::Call 'Oleaut32::SysFreeString(p r3)'
        System::Free $4
        System::Free $5
        ${IPropertyStore::Commit} $2 ""
        ${IUnknown::Release} $2 ""
        ${IPersistFile::Save} $1 '("${shortcut}",1)'
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

; Ends the copy running from this folder ($0: seconds it gets to quit by itself first). Matched by
; path: the Store's copy has the same exe name and stays. WMI, because this 32-bit installer's
; PowerShell can't read a 64-bit process's path from Get-Process.
!macro CLOSE_APP un
  Function ${un}CloseApp
    System::Call 'kernel32::SetEnvironmentVariable(t "BUNC_EXE", t "$INSTDIR\${EXE}")'
    nsExec::Exec `powershell -NoProfile -NonInteractive -Command "$$p = @(Get-CimInstance Win32_Process -Filter 'Name=''${EXE}''' | Where-Object ExecutablePath -eq $$env:BUNC_EXE | ForEach-Object { Get-Process -Id $$_.ProcessId -ErrorAction SilentlyContinue }); if ($0) { $$p | Wait-Process -Timeout $0 -ErrorAction SilentlyContinue }; $$p | Stop-Process -Force -ErrorAction SilentlyContinue"`
    Pop $1
  FunctionEnd
!macroend
!insertmacro CLOSE_APP ""
!insertmacro CLOSE_APP "un."

Function .onInit
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/P" $R1 ; "passive" (Tauri's other update mode): no questions either
  ${IfNot} ${Errors}
    SetSilent silent
  ${EndIf}
FunctionEnd

Section
  SetOutPath $INSTDIR
  ; An update: the app quit into this installer and is still on its way out.
  StrCpy $0 0
  ${If} ${Silent}
    StrCpy $0 10
  ${EndIf}
  Call CloseApp
  File "/oname=${EXE}" "${EXE_PATH}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\${EXE}"
  !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${NAME}.lnk"

  WriteRegStr HKCU "${DIRKEY}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\${EXE}"'
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "BunEco"
  WriteRegStr HKCU "${UNINSTKEY}" "URLInfoAbout" "https://riteshintro.github.io/BunConnect/"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" $0
SectionEnd

; /R (silent updates): start the app again, with what followed /ARGS.
Function .onInstSuccess
  ${If} ${Silent}
    ${GetParameters} $R0
    ClearErrors
    ${GetOptions} $R0 "/R" $R1
    ${IfNot} ${Errors}
      ${GetOptions} $R0 "/ARGS" $R1
      Exec '"$INSTDIR\${EXE}" $R1'
    ${EndIf}
  ${EndIf}
FunctionEnd

Section Uninstall
  StrCpy $0 0
  Call un.CloseApp
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk" ; the Tauri installer made one
  DeleteRegKey HKCU "${UNINSTKEY}"
  DeleteRegKey HKCU "${DIRKEY}"
  DeleteRegKey /ifempty HKCU "Software\BunEco"
  ; What the app turns on itself: start with Windows, and "Send with Bun Connect" in Explorer.
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${NAME}"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${NAME}"
  DeleteRegKey HKCU "Software\Classes\*\shell\BunConnect"
  DeleteRegKey HKCU "Software\Classes\Directory\shell\BunConnect"
  ; Pairings, chats and settings stay unless the user asks (an uninstall to reinstall keeps them).
  ${IfNot} ${Silent}
    MessageBox MB_YESNO|MB_DEFBUTTON2|MB_ICONQUESTION "Also delete your pairings, chats and settings?" IDNO keep
    RMDir /r "$APPDATA\${ID}"
    RMDir /r "$LOCALAPPDATA\${ID}"
    keep:
  ${EndIf}
SectionEnd
