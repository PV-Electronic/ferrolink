; FerroLink setup for Windows, per user: no administrator rights.
;
;   makensis -DVERSION=0.1.0 -DVERSION_NUMBER=0.1.0 -DEXE=<ferrolink.exe> -DOUTFILE=<setup.exe> ferrolink.nsi
;
; The program keeps config\ and logs\ in its own folder, so an update keeps them and the
; uninstaller leaves them.

Unicode true
!include "MUI2.nsh"

!ifndef VERSION
  !error "define VERSION"
!endif
!ifndef VERSION_NUMBER
  !error "define VERSION_NUMBER (digits and dots only)"
!endif
!ifndef EXE
  !error "define EXE"
!endif
!ifndef OUTFILE
  !error "define OUTFILE"
!endif

; makensis works from the folder of this script.
!ifndef ROOT
  !define ROOT "..\.."
!endif
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\FerroLink"
!define CLASSES "Software\Classes"
!define PROGID "FerroLink.rdp"
!define MENU_KEY "${CLASSES}\SystemFileAssociations\.rdp\shell\FerroLink"

Name "FerroLink"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\FerroLink"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

VIProductVersion "${VERSION_NUMBER}.0"
VIAddVersionKey "ProductName" "FerroLink"
VIAddVersionKey "CompanyName" "PV-Electronic"
VIAddVersionKey "FileDescription" "FerroLink setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "PV-Electronic, MIT licence"

!define MUI_ICON "ferrolink.ico"
!define MUI_UNICON "ferrolink.ico"
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\ferrolink.exe"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${ROOT}\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Explorer reads the file associations again.
!macro RefreshShell
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

; Adds or removes $INSTDIR in the user's PATH and tells running programs.
!macro UserPath ACTION
  nsExec::ExecToLog 'powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\path.ps1" ${ACTION} "$INSTDIR"'
  Pop $0
  ${If} $0 != 0
    DetailPrint "The PATH was not changed (PowerShell: $0)."
  ${EndIf}
  SendMessage ${HWND_BROADCAST} ${WM_WININICHANGE} 0 "STR:Environment" /TIMEOUT=5000
!macroend

Section "FerroLink (required)" SecProgram
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "/oname=ferrolink.exe" "${EXE}"
  File "ferrolink.ico"
  File "path.ps1"
  File "${ROOT}\LICENSE"
  File "${ROOT}\THIRD-PARTY-NOTICES.md"
  File "${ROOT}\packaging\licenses\THIRD-PARTY-LICENSES.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "FerroLink"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "PV-Electronic"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\ferrolink.ico"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ; The file type that the two .rdp options below use; on its own it changes nothing.
  WriteRegStr HKCU "${CLASSES}\${PROGID}" "" "RDP connection"
  WriteRegStr HKCU "${CLASSES}\${PROGID}\DefaultIcon" "" "$INSTDIR\ferrolink.ico"
  WriteRegStr HKCU "${CLASSES}\${PROGID}\shell\open\command" "" '"$INSTDIR\ferrolink.exe" "%1"'
SectionEnd

Section "Start menu shortcut" SecStartMenu
  CreateShortcut "$SMPROGRAMS\FerroLink.lnk" "$INSTDIR\ferrolink.exe" "" "$INSTDIR\ferrolink.ico"
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\FerroLink.lnk" "$INSTDIR\ferrolink.exe" "" "$INSTDIR\ferrolink.ico"
SectionEnd

Section "Right-click menu: Open with FerroLink" SecMenu
  WriteRegStr HKCU "${MENU_KEY}" "" "Open with FerroLink"
  WriteRegStr HKCU "${MENU_KEY}" "Icon" "$INSTDIR\ferrolink.ico"
  WriteRegStr HKCU "${MENU_KEY}\command" "" '"$INSTDIR\ferrolink.exe" "%1"'
  ; Also lists FerroLink under "Open with".
  WriteRegStr HKCU "${CLASSES}\.rdp\OpenWithProgids" "${PROGID}" ""
  !insertmacro RefreshShell
SectionEnd

Section /o "Open .rdp files with FerroLink (replaces mstsc)" SecDefault
  WriteRegStr HKCU "${CLASSES}\.rdp" "" "${PROGID}"
  !insertmacro RefreshShell
SectionEnd

Section /o "Add FerroLink to PATH" SecPath
  !insertmacro UserPath add
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecProgram} "The program and its licence files."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartMenu} "FerroLink in the Start menu."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "FerroLink on the desktop."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMenu} "Adds 'Open with FerroLink' when you right-click a .rdp file. The default program stays."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDefault} "A double-click on a .rdp file opens FerroLink instead of Remote Desktop Connection. If Windows still opens mstsc, choose FerroLink once under Open with > Always."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPath} "Run 'ferrolink' from any terminal (your user's PATH)."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  !insertmacro UserPath remove

  DeleteRegKey HKCU "${MENU_KEY}"
  DeleteRegValue HKCU "${CLASSES}\.rdp\OpenWithProgids" "${PROGID}"
  ReadRegStr $0 HKCU "${CLASSES}\.rdp" ""
  ${If} $0 == "${PROGID}"
    DeleteRegValue HKCU "${CLASSES}\.rdp" ""
  ${EndIf}
  DeleteRegKey /ifempty HKCU "${CLASSES}\.rdp\OpenWithProgids"
  DeleteRegKey /ifempty HKCU "${CLASSES}\.rdp"
  DeleteRegKey HKCU "${CLASSES}\${PROGID}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  !insertmacro RefreshShell

  Delete "$SMPROGRAMS\FerroLink.lnk"
  Delete "$DESKTOP\FerroLink.lnk"
  Delete "$INSTDIR\ferrolink.exe"
  Delete "$INSTDIR\ferrolink.ico"
  Delete "$INSTDIR\path.ps1"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.md"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\uninstall.exe"
  ; Stays when config\ or logs\ are in it.
  RMDir "$INSTDIR"
SectionEnd
