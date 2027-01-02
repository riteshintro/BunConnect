; Bun Connect Second Screen: the setup program on the website that puts the screen driver on a PC
; (NSIS 3). Build it with scripts/build-driver.ps1. Needs an administrator, as every driver does;
; Bun Connect itself doesn't, and finds the driver by itself once it's there.
Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel admin

!ifndef VERSION | FILES | OUTFILE
  !error "Pass /DVERSION=x.y.z /DFILES=<folder with the files> /DOUTFILE=<setup.exe>"
!endif
!define NAME "Bun Connect Second Screen"
!define EXE "second-screen-driver.exe"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

Name "${NAME}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${NAME}"
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} Setup"
VIAddVersionKey "CompanyName" "BunEco"
VIAddVersionKey "LegalCopyright" "MIT License"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh

!define MUI_ICON "..\desktop\assets\icon.ico"
!define MUI_UNICON "..\desktop\assets\icon.ico"
!define MUI_WELCOMEPAGE_TITLE "A second screen for this PC"
!define MUI_WELCOMEPAGE_TEXT "This adds the screen driver that Bun Connect needs to use a phone, tablet or laptop as a second screen of this PC.$\r$\n$\r$\nWindows will ask if you want to install software from $\"SignPath Foundation$\", who sign this driver. Choose Install. You don't need to tick $\"Always trust$\".$\r$\n$\r$\nThe driver is Virtual Display Driver, free and open source. To take it off again, uninstall ${NAME} in Windows Settings > Apps."
!define MUI_FINISHPAGE_TITLE "Ready"
!define MUI_FINISHPAGE_TEXT "$9$\r$\n$\r$\nOpen Bun Connect on your phone, tablet or laptop, pick this PC, and choose Second screen."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "VDD-LICENSE.txt"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

!macro REFUSE text
  MessageBox MB_OK|MB_ICONSTOP "${text}" /SD IDOK
  SetErrorLevel 2
  Quit
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    !insertmacro REFUSE "This needs 64-bit Windows."
  ${EndIf}
  ${IfNot} ${AtLeastWin10}
  ${OrIfNot} ${AtLeastBuild} 17763
    !insertmacro REFUSE "This needs Windows 11, or Windows 10 version 1809 or newer."
  ${EndIf}
  SetRegView 64
FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Section
  SetOutPath $INSTDIR
  File "${FILES}\${EXE}"
  File "${FILES}\MttVDD.inf"
  File "${FILES}\MttVDD.cat"
  File "${FILES}\MttVDD.dll"
  File "vdd_settings.xml"
  File "VDD-LICENSE.txt"
  DetailPrint "Installing the driver. Windows may ask about its publisher..."
  nsExec::ExecToStack '"$INSTDIR\${EXE}" install'
  Pop $0
  Pop $9 ; what it says
  DetailPrint "$9"
  ${If} $0 != 0
    Delete "$INSTDIR\*.*"
    SetOutPath $TEMP
    RMDir "$INSTDIR"
    MessageBox MB_OK|MB_ICONSTOP "$9" /SD IDOK
    SetErrorLevel 1
    Abort "The driver wasn't installed."
  ${EndIf}
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayName" "${NAME}"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTKEY}" "Publisher" "BunEco"
  WriteRegStr HKLM "${UNINSTKEY}" "URLInfoAbout" "https://riteshintro.github.io/BunConnect/"
  WriteRegStr HKLM "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKLM "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoRepair" 1
  WriteRegDWORD HKLM "${UNINSTKEY}" "EstimatedSize" 700
SectionEnd

Section Uninstall
  nsExec::ExecToStack '"$INSTDIR\${EXE}" remove'
  Pop $0
  Pop $9
  DetailPrint "$9"
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONSTOP "$9" /SD IDOK
    SetErrorLevel 1
    Abort "The driver is still on this PC."
  ${EndIf}
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\MttVDD.inf"
  Delete "$INSTDIR\MttVDD.cat"
  Delete "$INSTDIR\MttVDD.dll"
  Delete "$INSTDIR\vdd_settings.xml"
  Delete "$INSTDIR\VDD-LICENSE.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTKEY}"
SectionEnd
