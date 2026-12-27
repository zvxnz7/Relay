; Agent-only installer. Service registration remains an explicit administrator action.
Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"

!ifndef RELAY_AGENT_BIN
  !error "RELAY_AGENT_BIN must identify the agent executable"
!endif
!ifndef RELAY_OUTPUT
  !error "RELAY_OUTPUT must identify the output installer"
!endif
!ifndef RELAY_VERSION
  !error "RELAY_VERSION must identify the version"
!endif

Name "Relay Agent ${RELAY_VERSION}"
OutFile "${RELAY_OUTPUT}"
InstallDir "$PROGRAMFILES64\Relay Agent"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\RelayAgent"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Relay Agent requires 64-bit Windows."
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
  nsExec::ExecToStack '"$SYSDIR\sc.exe" query RelayAgent'
  Pop $0
  Pop $1
  ${If} $0 == 0
    MessageBox MB_ICONSTOP "Remove the RelayAgent Windows service before updating the agent."
    Abort
  ${EndIf}
FunctionEnd

Section "Relay Agent"
  SetOutPath "$INSTDIR"
  File /oname=relay-agent.exe "${RELAY_AGENT_BIN}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayName" "Relay Agent"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "DisplayVersion" "${RELAY_VERSION}"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Function un.onInit
  SetRegView 64
  nsExec::ExecToStack '"$SYSDIR\sc.exe" query RelayAgent'
  Pop $0
  Pop $1
  ${If} $0 == 0
    MessageBox MB_ICONSTOP "Remove the RelayAgent Windows service before uninstalling."
    Abort
  ${EndIf}
FunctionEnd

Section "Uninstall"
  Delete "$INSTDIR\relay-agent.exe"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTALL_KEY}"
SectionEnd
