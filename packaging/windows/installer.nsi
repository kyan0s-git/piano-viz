; piano-viz installer. Build with:  makensis /DVERSION=0.1.0 packaging\windows\installer.nsi
; (from the repo root, after `cargo build --release --bins`)
; Signing, when SIGN_CERT is set in the release workflow, happens to both
; the binaries before packing and the installer after.
Unicode true
!ifndef VERSION
  !define VERSION "0.0.0"
!endif
Name "piano-viz"
OutFile "..\..\dist\piano-viz-${VERSION}-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\piano-viz"
InstallDirRegKey HKCU "Software\piano-viz" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Icon "..\icons\piano-viz.ico"
UninstallIcon "..\icons\piano-viz.ico"

!include "MUI2.nsh"
!define MUI_ICON "..\icons\piano-viz.ico"
!define MUI_UNICON "..\icons\piano-viz.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\piano-viz.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "piano-viz"
  SetOutPath "$INSTDIR"
  File "..\..\target\release\piano-viz.exe"
  File "..\..\target\release\pv.exe"
  File "..\..\assets\grand.pvgrand"
  File "..\icons\piano-viz.ico"
  File "..\..\LICENSE-MIT"
  File "..\..\LICENSE-APACHE"
  WriteRegStr HKCU "Software\piano-viz" "InstallDir" "$INSTDIR"
  CreateShortcut "$SMPROGRAMS\piano-viz.lnk" "$INSTDIR\piano-viz.exe" "" "$INSTDIR\piano-viz.ico"
  ; Open .mid files with piano-viz (per user, no admin needed).
  WriteRegStr HKCU "Software\Classes\.mid\OpenWithProgids" "piano-viz.mid" ""
  WriteRegStr HKCU "Software\Classes\piano-viz.mid\shell\open\command" "" '"$INSTDIR\piano-viz.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\piano-viz.mid\DefaultIcon" "" "$INSTDIR\piano-viz.ico"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\piano-viz" "DisplayName" "piano-viz"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\piano-viz" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\piano-viz" "DisplayIcon" "$INSTDIR\piano-viz.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\piano-viz" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\piano-viz" "NoModify" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\piano-viz.exe"
  Delete "$INSTDIR\pv.exe"
  Delete "$INSTDIR\grand.pvgrand"
  Delete "$INSTDIR\piano-viz.ico"
  Delete "$INSTDIR\LICENSE-MIT"
  Delete "$INSTDIR\LICENSE-APACHE"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\piano-viz.lnk"
  DeleteRegKey HKCU "Software\Classes\piano-viz.mid"
  DeleteRegValue HKCU "Software\Classes\.mid\OpenWithProgids" "piano-viz.mid"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\piano-viz"
  DeleteRegKey HKCU "Software\piano-viz"
SectionEnd
