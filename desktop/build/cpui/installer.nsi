# -*- coding: UTF-8 -*-
Unicode true

####
## CPUI (Rust + headless Go backend) installer for HypoMux.
##
## This installer intentionally reuses the Wails installer's version metadata,
## install-directory resolution, protected Core directory, Core upgrade stop,
## durable setup transaction (desktop/internal/setup) and uninstaller safety
## rules. The differences are deliberate:
##   * desktop entrypoint is hypomux-ui.exe beside hypomux-backend.exe;
##   * the setup helper is staged separately as hypomux-cpui-setup.exe;
##   * WebView2 bootstrapper logic is omitted (CPUI does not use WebView2);
##   * for machine installs, HypoMuxCore is registered/started pinned to
##     hypomux-ui.exe with the sibling hypomux-backend.exe as the actual Core
##     pipe client, then hypomux-backend.exe --core-service-self-test verifies
##     the authenticated service handshake before commit. Existing Core service
##     upgrades are stopped/disabled first, failures roll back, and the
##     uninstaller removes the service;
##   * helper commands explicitly pass --layout cpui.
##
## desktop/build/windows/nsis/project.nsi is kept unchanged.
####

!include "LogicLib.nsh"
; Keep the same uninstall identity as the Wails installer so CPUI upgrades
; replace the registration and shortcuts instead of creating a second entry.
!define UNINST_KEY_NAME "HypoMux"
!define PRODUCT_EXECUTABLE "hypomux-ui.exe"
!define HYPOMUX_CPUI_SETUP_EXE "hypomux-cpui-setup.exe"

!include "${__FILEDIR__}\..\windows\nsis\version.nsh"

!ifndef HYPOMUX_CPUI_ARCH
    !define HYPOMUX_CPUI_ARCH "amd64"
!endif
!if "${HYPOMUX_CPUI_ARCH}" == "amd64"
    !define ARG_WAILS_AMD64_BINARY "cpui-payload-staged"
!else
    !if "${HYPOMUX_CPUI_ARCH}" == "arm64"
        !define ARG_WAILS_ARM64_BINARY "cpui-payload-staged"
    !else
        !error "Unsupported HYPOMUX_CPUI_ARCH: ${HYPOMUX_CPUI_ARCH}"
    !endif
!endif

!ifndef HYPOMUX_CPUI_STAGE_DIR
    !define HYPOMUX_CPUI_STAGE_DIR "${__FILEDIR__}\..\..\..\..\dist\cpui\staging"
!endif
!ifndef HYPOMUX_INSTALLER_OUTFILE
    !define HYPOMUX_INSTALLER_OUTFILE "${__FILEDIR__}\..\..\..\..\dist\cpui\HypoMux-CPUI-Setup-${INFO_PRODUCTVERSION}.exe"
!endif

; Includes x64.nsh/WinVer.nsh/FileFunc.nsh and shared shell-context macros.
!include "${__FILEDIR__}\..\windows\nsis\wails_tools.nsh"

!define HYPOMUX_CORE_SERVICE "HypoMuxCore"
; wails.setShellContext selects the common shell folders for machine installs,
; so $APPDATA resolves to FOLDERID_ProgramData in the code paths below.
!define HYPOMUX_PROTECTED_CORE_ROOT "$APPDATA\HypoMux\Core"
!define HYPOMUX_PROTECTED_CORE_BIN "${HYPOMUX_PROTECTED_CORE_ROOT}\bin"
!define HYPOMUX_CORE_POLICY_KEY "Software\HypoMux\CoreServicePolicy"
!define HYPOMUX_NESTED_UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\HypoMuxHypoMux"
!define HYPOMUX_LEGACY_INNO_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\{7637d353-b9c0-4145-bc81-7a474e534d07}_is1"

# The version information for this two must consist of 4 parts
VIProductVersion "${HYPOMUX_WINDOWS_VERSION}"
VIFileVersion    "${HYPOMUX_WINDOWS_VERSION}"

VIAddVersionKey "CompanyName"     "${INFO_COMPANYNAME}"
VIAddVersionKey "FileDescription" "${INFO_PRODUCTNAME} CPUI Installer"
VIAddVersionKey "ProductVersion"  "${INFO_PRODUCTVERSION}"
VIAddVersionKey "FileVersion"     "${INFO_PRODUCTVERSION}"
VIAddVersionKey "LegalCopyright"  "${INFO_COPYRIGHT}"
VIAddVersionKey "ProductName"     "${INFO_PRODUCTNAME}"

# Enable HiDPI support. https://nsis.sourceforge.io/Reference/ManifestDPIAware
ManifestDPIAware true
# WinVer.nsh relies on this declaration on Windows 8.1 and later. Windows 11
# uses the Windows 10 supportedOS identifier as well.
ManifestSupportedOS Win10

!include "MUI.nsh"

!if "${WAILS_INSTALL_SCOPE}" == "user"
    !define MUI_LANGDLL_REGISTRY_ROOT HKCU
!else
    !define MUI_LANGDLL_REGISTRY_ROOT HKLM
!endif
!define MUI_LANGDLL_REGISTRY_KEY "${UNINST_KEY}"
!define MUI_LANGDLL_REGISTRY_VALUENAME "InstallerLanguage"
!define MUI_LANGDLL_WINDOWTITLE "选择安装语言 / Select Setup Language"
!define MUI_LANGDLL_INFO "请选择安装程序使用的语言。 / Please select the setup language."

!define MUI_ICON "${__FILEDIR__}\..\windows\icon.ico"
!define MUI_UNICON "${__FILEDIR__}\..\windows\icon.ico"
!define MUI_FINISHPAGE_NOAUTOCLOSE
!define MUI_ABORTWARNING
!define MUI_CUSTOMFUNCTION_ABORT RollbackSetupTransaction

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_RESERVEFILE_LANGDLL

LangString WailsWin10Required ${LANG_ENGLISH} "This product is only supported on Windows 10 (Server 2016) and later."
LangString WailsWin10Required ${LANG_SIMPCHINESE} "本产品仅支持 Windows 10（Server 2016）及更高版本。"
LangString WailsArchitectureNotSupported ${LANG_ENGLISH} "This product cannot be installed on the current Windows architecture. Supported architectures: ${ARCH}."
LangString WailsArchitectureNotSupported ${LANG_SIMPCHINESE} "本产品无法安装到当前 Windows 架构。支持的架构：${ARCH}。"
LangString CoreDirectoryPrepareFailed ${LANG_ENGLISH} "Failed to prepare the protected HypoMux Core directory."
LangString CoreDirectoryPrepareFailed ${LANG_SIMPCHINESE} "无法准备受保护的 HypoMux Core 目录。"
LangString CoreDirectoryFinalizeFailed ${LANG_ENGLISH} "Failed to secure the HypoMux Core files."
LangString CoreDirectoryFinalizeFailed ${LANG_SIMPCHINESE} "无法保护 HypoMux Core 文件。"
LangString InstallPathInspectFailed ${LANG_ENGLISH} "Could not safely compare the previous and requested HypoMux installation directories."
LangString InstallPathInspectFailed ${LANG_SIMPCHINESE} "无法安全比较 HypoMux 的旧安装目录与新安装目录。"
LangString CoreServiceRemoving ${LANG_ENGLISH} "Stopping and removing HypoMux Core Service..."
LangString CoreServiceRemoving ${LANG_SIMPCHINESE} "正在停止并移除 HypoMux Core 服务……"
LangString CoreServiceRemoved ${LANG_ENGLISH} "HypoMux Core Service removed."
LangString CoreServiceRemoved ${LANG_SIMPCHINESE} "HypoMux Core 服务已移除。"
LangString CoreServiceRemoveFailed ${LANG_ENGLISH} "Failed to remove HypoMux Core Service. Exit code:"
LangString CoreServiceRemoveFailed ${LANG_SIMPCHINESE} "HypoMux Core 服务移除失败。退出代码："
LangString RunningAppClosing ${LANG_ENGLISH} "Closing the running HypoMux application..."
LangString RunningAppClosing ${LANG_SIMPCHINESE} "正在关闭运行中的 HypoMux…"
LangString RunningAppCloseFailed ${LANG_ENGLISH} "Setup could not close HypoMux automatically. Exit it (including the tray icon) and click Retry."
LangString RunningAppCloseFailed ${LANG_SIMPCHINESE} "安装程序无法自动关闭 HypoMux。请手动退出软件（包括托盘图标）后点击“重试”。"
LangString CoreServiceStopping ${LANG_ENGLISH} "Stopping HypoMux Core Service before updating files..."
LangString CoreServiceStopping ${LANG_SIMPCHINESE} "正在停止 HypoMux Core 服务以更新文件…"
LangString CoreServiceForceStopping ${LANG_ENGLISH} "The previous Core Service did not stop in time; terminating its service process..."
LangString CoreServiceForceStopping ${LANG_SIMPCHINESE} "旧版 Core 服务未能及时停止，正在结束其服务进程…"
LangString CoreServiceStopFailed ${LANG_ENGLISH} "Could not stop HypoMux Core Service. Setup cannot safely replace the application files."
LangString CoreServiceStopFailed ${LANG_SIMPCHINESE} "无法停止 HypoMux Core 服务，安装程序不能安全替换应用文件。"
LangString CoreServiceInstalling ${LANG_ENGLISH} "Installing and starting HypoMux Core Service..."
LangString CoreServiceInstalling ${LANG_SIMPCHINESE} "正在安装并启动 HypoMux Core 服务……"
LangString CoreServiceInstalled ${LANG_ENGLISH} "HypoMux Core Service installed and started."
LangString CoreServiceInstalled ${LANG_SIMPCHINESE} "HypoMux Core 服务已安装并启动。"
LangString CoreServiceInstallFailed ${LANG_ENGLISH} "Failed to install HypoMux Core Service. Exit code:"
LangString CoreServiceInstallFailed ${LANG_SIMPCHINESE} "HypoMux Core 服务安装失败。退出代码："
LangString CoreProcessStopping ${LANG_ENGLISH} "Checking existing HypoMux Core files before installation..."
LangString CoreProcessStopping ${LANG_SIMPCHINESE} "正在检查安装前已有的 HypoMux Core 文件…"
LangString CoreProcessStopFailed ${LANG_ENGLISH} "HypoMux Core update check failed. See the diagnostic information below."
LangString CoreProcessStopFailed ${LANG_SIMPCHINESE} "HypoMux Core 更新检查失败。请查看下方诊断信息。"
LangString CoreCheckDetails ${LANG_ENGLISH} "Result: $0$\r$\nFile: $HypoMuxCoreCheckTarget$\r$\nReport: $HypoMuxCoreCheckLog$\r$\n$1"
LangString CoreCheckDetails ${LANG_SIMPCHINESE} "返回值：$0$\r$\n文件：$HypoMuxCoreCheckTarget$\r$\n报告：$HypoMuxCoreCheckLog$\r$\n$1"
LangString CoreCheckLogUnavailable ${LANG_ENGLISH} "Could not write report; copy this message."
LangString CoreCheckLogUnavailable ${LANG_SIMPCHINESE} "无法写入报告，请复制或截图保存此信息。"
LangString InstallerAlreadyRunning ${LANG_ENGLISH} "HypoMux Setup is already running. Finish or close it before starting another installer."
LangString InstallerAlreadyRunning ${LANG_SIMPCHINESE} "HypoMux 安装程序已在运行，请先完成或关闭它。"
LangString LegacyInstallRemoving ${LANG_ENGLISH} "Removing the previous HypoMux installation before migrating files..."
LangString LegacyInstallRemoving ${LANG_SIMPCHINESE} "正在移除旧版 HypoMux 并迁移安装目录…"
LangString LegacyInstallRemoveFailed ${LANG_ENGLISH} "The previous HypoMux installation could not be removed safely."
LangString LegacyInstallRemoveFailed ${LANG_SIMPCHINESE} "无法安全移除旧版 HypoMux，安装已停止。"
LangString LegacyNetworkRecovering ${LANG_ENGLISH} "Recovering network state left by HypoMux v2.2.0..."
LangString LegacyNetworkRecovering ${LANG_SIMPCHINESE} "正在恢复 HypoMux v2.2.0 的网络状态…"
LangString LegacyNetworkRecoverFailed ${LANG_ENGLISH} "Could not safely recover the network state left by HypoMux v2.2.0."
LangString LegacyNetworkRecoverFailed ${LANG_SIMPCHINESE} "无法安全恢复 HypoMux v2.2.0 的网络状态，安装已停止。"
LangString WailsNetworkRecoverFailed ${LANG_ENGLISH} "Could not safely recover the network state left by the previous HypoMux release."
LangString WailsNetworkRecoverFailed ${LANG_SIMPCHINESE} "无法安全恢复上一版 HypoMux 的网络状态，安装已停止。"

!define WAILS_WIN10_REQUIRED "$(WailsWin10Required)"
!define WAILS_ARCHITECTURE_NOT_SUPPORTED "$(WailsArchitectureNotSupported)"

## Signing hooks are intentionally pre-reserved but disabled by default; the
## packaging script (package.ps1) supports HYPOMUX_CPUI_SIGN_COMMAND and
## HYPOMUX_CPUI_SIGN_INSTALLER_COMMAND hooks. No signing is executed by the
## default build. To sign the installer/uninstaller embedded by NSIS, enable
## these hooks with a provisioned certificate:
#!uninstfinalize 'signtool sign /fd SHA256 /tr "%TIMESTAMP_SERVER%" /td SHA256 "%CERTIFICATE%" "%1"'
#!finalize 'signtool sign /fd SHA256 /tr "%TIMESTAMP_SERVER%" /td SHA256 "%CERTIFICATE%" "%1"'

Name "${INFO_PRODUCTNAME}"
OutFile "${HYPOMUX_INSTALLER_OUTFILE}"
InstallDir "" ; Preserve /D=; resolve the default in .onInit using the 64-bit registry.
ShowInstDetails show

Var HypoMuxSetupActive
Var HypoMuxSetupOperation
Var HypoMuxSetupLog
Var HypoMuxSetupHelper

Var HypoMuxPreviousInstallDir
Var HypoMuxInstallPathChanged
Var HypoMuxAutostartEnabled
Var HypoMuxCoreCheckTarget
Var HypoMuxCoreCheckLog

!macro HypoMuxClearInheritedPSModulePath
   ; PowerShell 7 normally substitutes a Windows PowerShell-only module path
   ; when it launches powershell.exe directly. NSIS breaks that direct parent
   ; chain, so remove the inherited value in this process and let every Windows
   ; PowerShell 5.1 child reconstruct its own default PSModulePath.
   System::Call 'kernel32::SetEnvironmentVariable(t "PSModulePath", p 0)'
!macroend

!macro HypoMuxEnsureSingleInstaller
   ; A machine-wide mutex prevents two installers from racing while one of
   ; them stops and replaces the Core service files.
   System::Call 'kernel32::CreateMutex(p 0, i 0, t "Global\HypoMux-Installer-4C1461C5-0555-4F4C-9D47-6619C5167414") p .r0 ?e'
   Pop $1
   ${If} $0 == 0
   ${OrIf} $1 == 183
       IfSilent hypoMuxSingleInstanceAbort 0
       MessageBox MB_OK|MB_ICONEXCLAMATION "$(InstallerAlreadyRunning)"
       hypoMuxSingleInstanceAbort:
       SetErrorLevel 66
       Abort
   ${EndIf}
!macroend

Function HypoMuxCheckPlatform
   ; WinVer.nsh is the primary check. Some modified Windows installations and
   ; future builds can still expose a compatibility version, so fall back to
   ; the protected CurrentVersion registry data before rejecting the system.
   ${If} ${AtLeastWin10}
       Goto hypoMuxPlatformArchitecture
   ${EndIf}

   SetRegView 64
   ClearErrors
   ReadRegDWORD $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentMajorVersionNumber"
   IfErrors hypoMuxPlatformCheckBuild
   IntCmp $0 10 hypoMuxPlatformArchitecture hypoMuxPlatformUnsupportedWindows hypoMuxPlatformArchitecture

hypoMuxPlatformCheckBuild:
   ClearErrors
   ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
   IfErrors hypoMuxPlatformUnsupportedWindows
   ; Windows 10 starts at build 10240; Server 2016 is newer (14393).
   IntCmp $0 10240 hypoMuxPlatformArchitecture hypoMuxPlatformUnsupportedWindows hypoMuxPlatformArchitecture

hypoMuxPlatformUnsupportedWindows:
   IfSilent hypoMuxPlatformSilentWindows hypoMuxPlatformVisibleWindows
hypoMuxPlatformSilentWindows:
   SetErrorLevel 64
   Abort
hypoMuxPlatformVisibleWindows:
   MessageBox MB_OK "${WAILS_WIN10_REQUIRED}"
   Quit

hypoMuxPlatformArchitecture:
   !ifdef SUPPORTS_AMD64
       ${If} ${IsNativeAMD64}
           Return
       ${EndIf}
   !endif
   !ifdef SUPPORTS_ARM64
       ${If} ${IsNativeARM64}
           Return
       ${EndIf}
   !endif

   IfSilent hypoMuxPlatformSilentArchitecture hypoMuxPlatformVisibleArchitecture
hypoMuxPlatformSilentArchitecture:
   SetErrorLevel 65
   Abort
hypoMuxPlatformVisibleArchitecture:
   MessageBox MB_OK "${WAILS_ARCHITECTURE_NOT_SUPPORTED}"
   Quit
FunctionEnd

!include "${__FILEDIR__}\..\windows\nsis\install-directory.nsh"

; Payload integrity: compute the SHA-256 of every staged CPUI binary while
; compiling and embed the digests into the (signed) installer. The elevated
; setup helper re-hashes the staged files against these digests before it
; mutates anything, so bytes swapped inside the user-writable staging
; directory between extraction and the privileged run are rejected.
!tempfile HYPOMUX_PAYLOAD_DIGESTS
!system 'powershell -NoProfile -ExecutionPolicy Bypass -File "${__FILEDIR__}\compute-payload-hashes.ps1" -StageDir "${HYPOMUX_CPUI_STAGE_DIR}" -OutFile "${HYPOMUX_PAYLOAD_DIGESTS}"'
!include "${HYPOMUX_PAYLOAD_DIGESTS}"
!ifdef HYPOMUX_PAYLOAD_SHA256
   !delfile "${HYPOMUX_PAYLOAD_DIGESTS}"
   !undef HYPOMUX_PAYLOAD_DIGESTS
!else
   !error "payload SHA-256 computation failed; refusing to build an installer without payload integrity digests"
!endif

Function .onInit
   SetErrorLevel 1 ; Success is assigned only after transaction commit.
   !insertmacro HypoMuxClearInheritedPSModulePath
   !insertmacro MUI_LANGDLL_DISPLAY
   !insertmacro HypoMuxEnsureSingleInstaller
   Call HypoMuxCheckPlatform
   !insertmacro wails.setShellContext
   Call RecoverInterruptedSetup
   StrCpy $HypoMuxPreviousInstallDir ""
   StrCpy $HypoMuxInstallPathChanged "0"
   StrCpy $HypoMuxAutostartEnabled "0"
   ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "HypoMux"
   ${If} $0 != ""
       StrCpy $HypoMuxAutostartEnabled "1"
   ${EndIf}
   SetRegView 64
   !if "${WAILS_INSTALL_SCOPE}" == "user"
       ReadRegStr $HypoMuxPreviousInstallDir HKCU "${UNINST_KEY}" "InstallLocation"
   !else
       SetRegView 64
       ReadRegStr $HypoMuxPreviousInstallDir HKLM "${UNINST_KEY}" "InstallLocation"
   !endif
   ${If} $HypoMuxPreviousInstallDir == ""
       ReadRegStr $HypoMuxPreviousInstallDir SHELL_CONTEXT "${HYPOMUX_NESTED_UNINST_KEY}" "InstallLocation"
   ${EndIf}
   ${If} $HypoMuxPreviousInstallDir == ""
       ReadRegStr $HypoMuxPreviousInstallDir SHELL_CONTEXT "${HYPOMUX_LEGACY_INNO_KEY}" "InstallLocation"
   ${EndIf}
   Call HypoMuxInitializeInstallDir
FunctionEnd

Function un.onInit
   !insertmacro HypoMuxClearInheritedPSModulePath
   !insertmacro MUI_UNGETLANGUAGE
   !insertmacro HypoMuxEnsureSingleInstaller
   !insertmacro wails.setShellContext
   Call un.StageSetupHelper
   nsExec::ExecToStack /TIMEOUT=180000 '"$HypoMuxSetupHelper" recover --scope ${WAILS_INSTALL_SCOPE} --layout cpui'
   Pop $0
   Pop $1
   ${If} $0 != 0
       IfSilent unRecoveryFailed
       MessageBox MB_OK|MB_ICONSTOP "Incomplete setup recovery must finish before uninstalling.$\r$\n$1"
       unRecoveryFailed:
       SetErrorLevel 75
       Abort
   ${EndIf}
FunctionEnd

Function RemoveLegacyAutostartTask
    ; v2.2.0 used a highest-privilege logon task. Remove the exact
    ; application-owned task on every install/upgrade instead of relying on
    ; the legacy uninstaller registration still being intact.
    nsExec::ExecToStack /TIMEOUT=15000 '"$SYSDIR\schtasks.exe" /Delete /TN "\HypoMuxAutoStart" /F'
    Pop $0
    Pop $1
FunctionEnd

Function un.RemoveLegacyAutostartTask
    nsExec::ExecToStack /TIMEOUT=15000 '"$SYSDIR\schtasks.exe" /Delete /TN "\HypoMuxAutoStart" /F'
    Pop $0
    Pop $1
FunctionEnd

Function RestoreAutostart
    ${If} $HypoMuxAutostartEnabled == "1"
        ; A legacy uninstaller may have removed this value, and a changed
        ; install directory makes the previous command invalid. Preserve the
        ; preference while always committing the newly installed executable.
        WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "HypoMux" '$\"$INSTDIR\${PRODUCT_EXECUTABLE}$\" --silent'
    ${EndIf}
FunctionEnd

Function CloseRunningHypoMux
    ; Do not make a fresh install depend on a script for closing an old UI.
    ; A stale registry entry alone does not establish that an old app exists.
    IfFileExists "$INSTDIR\${PRODUCT_EXECUTABLE}" closeRetry
    IfFileExists "$INSTDIR\hypomux-backend.exe" closeRetry
    IfFileExists "$INSTDIR\hypomux.exe" closeRetry
    ${If} $HypoMuxPreviousInstallDir != ""
        IfFileExists "$HypoMuxPreviousInstallDir\${PRODUCT_EXECUTABLE}" closeRetry
        IfFileExists "$HypoMuxPreviousInstallDir\hypomux-backend.exe" closeRetry
        IfFileExists "$HypoMuxPreviousInstallDir\hypomux.exe" closeRetry
    ${EndIf}
    IfFileExists "$PROGRAMFILES64\HypoMux\${PRODUCT_EXECUTABLE}" closeRetry
    IfFileExists "$PROGRAMFILES64\HypoMux\hypomux-backend.exe" closeRetry
    IfFileExists "$PROGRAMFILES64\HypoMux\hypomux.exe" closeRetry
    IfFileExists "$PROGRAMFILES64\HypoMux\HypoMux\${PRODUCT_EXECUTABLE}" closeRetry
    IfFileExists "$PROGRAMFILES64\HypoMux\HypoMux\hypomux-backend.exe" closeRetry
    IfFileExists "$PROGRAMFILES64\HypoMux\HypoMux\hypomux.exe" closeRetry
    Return
closeRetry:
    SetDetailsPrint textonly
    DetailPrint "$(RunningAppClosing)"
    SetDetailsPrint both
    ; taskkill is native and exits with 128 once no matching process remains.
    ; Only the exact HypoMux-owned image names are terminated.
    StrCpy $2 0
closePoll:
    nsExec::ExecToStack /TIMEOUT=10000 '"$SYSDIR\taskkill.exe" /F /IM "hypomux-ui.exe"'
    Pop $0
    Pop $1
    ${If} $0 == 128
        nsExec::ExecToStack /TIMEOUT=10000 '"$SYSDIR\taskkill.exe" /F /IM "hypomux-backend.exe"'
        Pop $0
        Pop $1
        ${If} $0 == 128
            nsExec::ExecToStack /TIMEOUT=10000 '"$SYSDIR\taskkill.exe" /F /IM "hypomux.exe"'
            Pop $0
            Pop $1
            ${If} $0 == 128
                Return
            ${EndIf}
        ${EndIf}
    ${EndIf}
    IntOp $2 $2 + 1
    ${If} $2 < 20
        Sleep 250
        Goto closePoll
    ${EndIf}
    DetailPrint "Result: $0; $1"
    IfSilent closeAbort 0
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(RunningAppCloseFailed)$\r$\nResult: $0$\r$\n$1" IDRETRY closeRetry
    closeAbort:
    SetErrorLevel 68
    Call RollbackSetupTransaction
    Abort "$(RunningAppCloseFailed)"
FunctionEnd

Function StopCoreServiceForUpgrade
    SetDetailsPrint textonly
    DetailPrint "$(CoreServiceStopping)"
    SetDetailsPrint both
    ; Disable restart before requesting a stop. A previous Core can have
    ; recovery actions, and install-service restores Automatic start after
    ; the new payload is applied. The service stays stopped/disabled until
    ; then, and the uninstaller removes it.
    nsExec::ExecToStack /TIMEOUT=10000 '"$SYSDIR\sc.exe" query "${HYPOMUX_CORE_SERVICE}"'
    Pop $0
    Pop $1
    ${If} $0 == 1060
        Return
    ${EndIf}
    ${If} $0 != 0
        DetailPrint "Result: $0; $1"
        Call RollbackSetupTransaction
    Abort "$(CoreServiceStopFailed) $0"
    ${EndIf}
    nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\sc.exe" config "${HYPOMUX_CORE_SERVICE}" start= disabled'
    Pop $0
    ${If} $0 != 0
        Call RollbackSetupTransaction
    Abort "$(CoreServiceStopFailed)"
    ${EndIf}

    ; sc.exe only submits the stop request. Waiting is kept in a separate
    ; bounded process so a deadlocked legacy service cannot freeze Setup.
    nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\sc.exe" stop "${HYPOMUX_CORE_SERVICE}"'
    Pop $0
    nsExec::ExecToStack /TIMEOUT=30000 '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "try { (Get-Service -Name ${HYPOMUX_CORE_SERVICE} -ErrorAction Stop).WaitForStatus([System.ServiceProcess.ServiceControllerStatus]::Stopped, [TimeSpan]::FromSeconds(20)); exit 0 } catch { [Console]::Error.WriteLine($$_.Exception.Message); exit 2 }"'
    Pop $0
    Pop $1
    ${If} $0 == 0
        Return
    ${EndIf}
    DetailPrint "$(CoreServiceForceStopping)"
    ; Old releases could deadlock in synchronous ConnectNamedPipe. Terminate
    ; only the process hosting HypoMuxCore; automatic restart is already off.
    nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\taskkill.exe" /F /FI "SERVICES eq ${HYPOMUX_CORE_SERVICE}"'
    Pop $0
    ; Killing the process is asynchronous with SCM state updates. Wait for a
    ; bounded stopped state instead of one fixed sleep and a CIM snapshot.
    nsExec::ExecToStack /TIMEOUT=15000 '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "try { (Get-Service -Name ${HYPOMUX_CORE_SERVICE} -ErrorAction Stop).WaitForStatus([System.ServiceProcess.ServiceControllerStatus]::Stopped, [TimeSpan]::FromSeconds(10)); exit 0 } catch { [Console]::Error.WriteLine($$_.Exception.Message); exit 2 }"'
    Pop $0
    Pop $1
    ${If} $0 != 0
        DetailPrint "$1"
        Call RollbackSetupTransaction
    Abort "$(CoreServiceStopFailed)"
    ${EndIf}
FunctionEnd

Function DetermineInstallPathChange
    StrCpy $HypoMuxInstallPathChanged "0"
    ${If} $HypoMuxPreviousInstallDir == ""
        Return
    ${EndIf}
    GetFullPathName $2 "$HypoMuxPreviousInstallDir"
    GetFullPathName $3 "$INSTDIR"
    ${If} $2 == $3
        Return
    ${EndIf}
    ClearErrors
    CreateDirectory "$INSTDIR"
    IfErrors 0 +3
        Call RollbackSetupTransaction
    Abort "$(InstallPathInspectFailed)"
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File /oname=compare-install-directories.ps1 "${__FILEDIR__}\..\windows\nsis\compare-install-directories.ps1"
    nsExec::ExecToStack /TIMEOUT=30000 '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\compare-install-directories.ps1" -PreviousPath "$HypoMuxPreviousInstallDir" -RequestedPath "$INSTDIR"'
    Pop $0
    Pop $1
    ${If} $0 == 0
        Return
    ${EndIf}
    ${If} $0 == 1
        StrCpy $HypoMuxInstallPathChanged "1"
        Return
    ${EndIf}
    DetailPrint "$1"
    Call RollbackSetupTransaction
    Abort "$(InstallPathInspectFailed)"
FunctionEnd

Function StopCoreProcessesForUpgrade
    SetDetailsPrint textonly
    DetailPrint "$(CoreProcessStopping)"
    SetDetailsPrint both
    stopCoreProcessesRetry:

    ; If the user changed the directory on the installer page, the previous
    ; registered Core still has to be unlocked before its exact owned files
    ; can be removed after the new installation commits.
    ${If} $HypoMuxInstallPathChanged == "1"
        StrCpy $HypoMuxCoreCheckTarget "$HypoMuxPreviousInstallDir\bin\hypomux-engine.exe"
        Call CheckExistingCoreForUpgrade
        ${If} $0 != 0
            Goto stopCoreProcessesFailed
        ${EndIf}
    ${EndIf}

    StrCpy $HypoMuxCoreCheckTarget "$INSTDIR\bin\hypomux-engine.exe"
    Call CheckExistingCoreForUpgrade
    ${If} $0 != 0
        Goto stopCoreProcessesFailed
    ${EndIf}
    !if "${WAILS_INSTALL_SCOPE}" != "user"
        ; The service image is separate from the desktop copy. Check it before
        ; PrepareProtectedCoreDirectory attempts to remove the old payload.
        StrCpy $HypoMuxCoreCheckTarget "${HYPOMUX_PROTECTED_CORE_BIN}\hypomux-engine.exe"
        Call CheckExistingCoreForUpgrade
        ${If} $0 != 0
            Goto stopCoreProcessesFailed
        ${EndIf}
    !endif
    Return

    stopCoreProcessesFailed:
    Call LogCoreUpgradeCheckFailure
    IfSilent stopCoreProcessesAbort 0
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "$(CoreProcessStopFailed)$\r$\n$\r$\n$(CoreCheckDetails)" IDRETRY stopCoreProcessesRetry
    stopCoreProcessesAbort:
    SetErrorLevel 67
    Call RollbackSetupTransaction
    Abort "$(CoreProcessStopFailed)"
FunctionEnd

Function CheckExistingCoreForUpgrade
    ; A fresh or partially removed installation has no old file to unlock.
    ; Do this in NSIS before extracting or launching the PowerShell helper.
    ; Existing files retain the path-scoped process and write-access checks.
    StrCpy $0 "0"
    StrCpy $1 ""
    IfFileExists "$HypoMuxCoreCheckTarget" 0 coreUpgradeCheckDone
    InitPluginsDir
    SetOutPath "$PLUGINSDIR"
    File /oname=stop-core-for-upgrade.ps1 "${__FILEDIR__}\..\windows\nsis\stop-core-for-upgrade.ps1"
    nsExec::ExecToStack /TIMEOUT=30000 '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\stop-core-for-upgrade.ps1" -EnginePath "$HypoMuxCoreCheckTarget"'
    Pop $0
    Pop $1
    coreUpgradeCheckDone:
FunctionEnd

Function LogCoreUpgradeCheckFailure
    ; Preserve the return value even when the child emitted no text or never
    ; started. The detail list alone is not a durable diagnostic record.
    Push $2
    ClearErrors
    GetTempFileName $HypoMuxCoreCheckLog "$TEMP"
    IfErrors coreCheckLogFailed
    FileOpen $2 "$HypoMuxCoreCheckLog" w
    IfErrors coreCheckLogFailed
    FileWriteWord $2 0xFEFF
    FileWriteUTF16LE $2 "HypoMux ${INFO_PRODUCTVERSION} Core update check$\r$\n"
    FileWriteUTF16LE $2 "Result: $0$\r$\nTarget: $HypoMuxCoreCheckTarget$\r$\n"
    FileWriteUTF16LE $2 "PowerShell: $SYSDIR\WindowsPowerShell\v1.0\powershell.exe$\r$\n"
    FileWriteUTF16LE $2 "Helper: $PLUGINSDIR\stop-core-for-upgrade.ps1$\r$\nOutput: $1$\r$\n"
    FileClose $2
    IfErrors coreCheckLogFailed
    Goto coreCheckLogDone
    coreCheckLogFailed:
    StrCpy $HypoMuxCoreCheckLog "$(CoreCheckLogUnavailable)"
    coreCheckLogDone:
    DetailPrint "$(CoreCheckDetails)"
    Pop $2
FunctionEnd

Function RecoverLegacyV22Network
    !if "${WAILS_INSTALL_SCOPE}" != "user"
        SetRegView 64
        ReadRegStr $0 HKLM "${HYPOMUX_LEGACY_INNO_KEY}" "UninstallString"
        ${If} $0 == ""
            IfFileExists "$PROGRAMFILES64\HypoMux\python313.dll" 0 legacyV22RecoveryDone
        ${EndIf}

        ; v2.2.0 has no --recover-network command. Launching the old executable
        ; with that argument starts its full UI and makes nsExec wait forever.
        ; Use a dedicated, bounded recovery script instead. It only terminates
        ; backend processes owned by the old installation and only clears the
        ; WinINet proxy when it exactly matches the ports in legacy config.json.
        DetailPrint "$(LegacyNetworkRecovering)"
        InitPluginsDir
        SetOutPath "$PLUGINSDIR"
        File /oname=legacy-v22-recover.ps1 "${__FILEDIR__}\..\windows\nsis\legacy-v22-recover.ps1"
        nsExec::ExecToStack /TIMEOUT=120000 '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$PLUGINSDIR\legacy-v22-recover.ps1" -InstallRoot "$PROGRAMFILES64\HypoMux" -DataRoot "$PROFILE\.hypomux"'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
    Abort "$(LegacyNetworkRecoverFailed)"
        ${EndIf}
        legacyV22RecoveryDone:
    !endif
FunctionEnd

Function RecoverCPUIInstallations
    ; Recover the current directory's engine/backend and any legacy Wails
    ; desktop entry that may have been replaced in the same directory.
    IfFileExists "$INSTDIR\bin\hypomux-engine.exe" 0 cpuiEngineCollected
        nsExec::ExecToStack /TIMEOUT=60000 '"$INSTDIR\bin\hypomux-engine.exe" recover'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
        ${EndIf}
    cpuiEngineCollected:
    IfFileExists "$INSTDIR\hypomux-backend.exe" 0 cpuiBackendRecoverDone
        nsExec::ExecToStack /TIMEOUT=60000 '"$INSTDIR\hypomux-backend.exe" --recover-network'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
        ${EndIf}
    cpuiBackendRecoverDone:
    IfFileExists "$INSTDIR\hypomux.exe" 0 legacyWailsUiRecoverDone
        nsExec::ExecToStack /TIMEOUT=60000 '"$INSTDIR\hypomux.exe" --recover-network'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
        ${EndIf}
    legacyWailsUiRecoverDone:

    !if "${WAILS_INSTALL_SCOPE}" != "user"
        ; Recover the short-lived duplicated Company/Product layout shipped by
        ; earlier migration builds before its uninstaller removes that tree.
        IfFileExists "$PROGRAMFILES64\HypoMux\HypoMux\bin\hypomux-engine.exe" 0 nestedCPUIEngineDone
            nsExec::ExecToStack /TIMEOUT=60000 '"$PROGRAMFILES64\HypoMux\HypoMux\bin\hypomux-engine.exe" recover'
            Pop $0
            Pop $1
            ${If} $0 != 0
                DetailPrint "$1"
                Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
            ${EndIf}
        nestedCPUIEngineDone:
        IfFileExists "$PROGRAMFILES64\HypoMux\HypoMux\hypomux-backend.exe" 0 nestedCPUIBackendDone
            nsExec::ExecToStack /TIMEOUT=60000 '"$PROGRAMFILES64\HypoMux\HypoMux\hypomux-backend.exe" --recover-network'
            Pop $0
            Pop $1
            ${If} $0 != 0
                DetailPrint "$1"
                Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
            ${EndIf}
        nestedCPUIBackendDone:
        IfFileExists "$PROGRAMFILES64\HypoMux\HypoMux\hypomux.exe" 0 nestedCPUIUiDone
            nsExec::ExecToStack /TIMEOUT=60000 '"$PROGRAMFILES64\HypoMux\HypoMux\hypomux.exe" --recover-network'
            Pop $0
            Pop $1
            ${If} $0 != 0
                DetailPrint "$1"
                Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
            ${EndIf}
        nestedCPUIUiDone:
    !endif
FunctionEnd

Function RecoverPreviousInstallation
    ${If} $HypoMuxInstallPathChanged != "1"
        Return
    ${EndIf}

    ; A changed destination must still recover the registered build. Otherwise
    ; killing its UI can leave WinINet proxy state behind while all later
    ; recovery probes incorrectly inspect only the new, empty directory.
    IfFileExists "$HypoMuxPreviousInstallDir\bin\hypomux-engine.exe" 0 previousCPUIEngineDone
        nsExec::ExecToStack /TIMEOUT=60000 '"$HypoMuxPreviousInstallDir\bin\hypomux-engine.exe" recover'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
        ${EndIf}
    previousCPUIEngineDone:
    IfFileExists "$HypoMuxPreviousInstallDir\hypomux-backend.exe" 0 previousCPUIBackendDone
        nsExec::ExecToStack /TIMEOUT=60000 '"$HypoMuxPreviousInstallDir\hypomux-backend.exe" --recover-network'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
        ${EndIf}
    previousCPUIBackendDone:
    IfFileExists "$HypoMuxPreviousInstallDir\hypomux.exe" 0 previousCPUIUiDone
        nsExec::ExecToStack /TIMEOUT=60000 '"$HypoMuxPreviousInstallDir\hypomux.exe" --recover-network'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
    Abort "$(WailsNetworkRecoverFailed)"
        ${EndIf}
    previousCPUIUiDone:
FunctionEnd

Function RemovePreviousInstallation
    ${If} $HypoMuxInstallPathChanged != "1"
        Return
    ${EndIf}
    ; Native cleanup validates links and directory identity before deleting
    ; exact old files. A cleanup failure cannot undo the committed new install.
    nsExec::ExecToStack /TIMEOUT=60000 '"$HypoMuxSetupHelper" cleanup-previous --scope ${WAILS_INSTALL_SCOPE} --layout cpui --previous-dir "$HypoMuxPreviousInstallDir\." --install-dir "$INSTDIR\."'
    Pop $0
    Pop $1
    DetailPrint "$1"
FunctionEnd

Function RemoveLegacyInstallations
    ; Payload is committed first. Never run a legacy uninstaller over the new
    ; application, or recursively delete nested/custom installation folders.
    !if "${WAILS_INSTALL_SCOPE}" != "user"
        DeleteRegKey HKLM "${HYPOMUX_NESTED_UNINST_KEY}"
        DeleteRegKey HKLM "${HYPOMUX_LEGACY_INNO_KEY}"
    !else
        DeleteRegKey HKCU "${HYPOMUX_NESTED_UNINST_KEY}"
    !endif
FunctionEnd

!macro HypoMuxHardenStagingDirectory DIRECTORY
   ; The elevated helper and the CPUI payloads are staged under the user's
   ; temp directory, where same-user malware could otherwise swap them between
   ; extraction and the privileged run. Restrict the directory to
   ; SYSTEM/Administrators, hand ownership to Administrators and apply an
   ; inheritable High mandatory label, so an unprivileged caller can neither
   ; write nor replace the staged bytes. The setup helper independently
   ; verifies the directory and payload digests (see internal/setup), so a
   ; hardening failure here aborts instead of continuing unprotected.
   !if "${WAILS_INSTALL_SCOPE}" != "user"
       nsExec::ExecToStack /TIMEOUT=15000 '"$SYSDIR\icacls.exe" "${DIRECTORY}" /inheritance:r /grant:r "*S-1-5-18:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F"'
       Pop $0
       Pop $1
       ${If} $0 != 0
           MessageBox MB_OK|MB_ICONSTOP "Failed to protect the setup staging directory: $1"
           SetErrorLevel 69
           Abort
       ${EndIf}
       nsExec::ExecToStack /TIMEOUT=15000 '"$SYSDIR\icacls.exe" "${DIRECTORY}" /setowner "*S-1-5-32-544"'
       Pop $0
       Pop $1
       ${If} $0 != 0
           MessageBox MB_OK|MB_ICONSTOP "Failed to protect the setup staging directory: $1"
           SetErrorLevel 69
           Abort
       ${EndIf}
       nsExec::ExecToStack /TIMEOUT=15000 '"$SYSDIR\icacls.exe" "${DIRECTORY}" /setintegritylevel "(OI)(CI)H"'
       Pop $0
       Pop $1
       ${If} $0 != 0
           MessageBox MB_OK|MB_ICONSTOP "Failed to protect the setup staging directory: $1"
           SetErrorLevel 69
           Abort
       ${EndIf}
   !endif
!macroend

!macro HypoMuxStagePayload PREFIX
Function ${PREFIX}StageSetupHelper
    InitPluginsDir
    !insertmacro HypoMuxHardenStagingDirectory "$PLUGINSDIR"
    StrCpy $HypoMuxSetupHelper "$PLUGINSDIR\payload\${HYPOMUX_CPUI_SETUP_EXE}"
    !if "${WAILS_INSTALL_SCOPE}" == "user"
        StrCpy $HypoMuxSetupLog "$LOCALAPPDATA\HypoMux\SetupTransaction\installer-errors.log"
    !else
        StrCpy $HypoMuxSetupLog "$APPDATA\HypoMux\SetupTransaction\installer-errors.log"
    !endif
    ; SetOutPath creates the payload directory before the helper path is
    ; checked so the hardening below always sees a real directory.
    SetOutPath "$PLUGINSDIR\payload"
    !insertmacro HypoMuxHardenStagingDirectory "$PLUGINSDIR\payload"
    ; .onInit stages the helper only when it has a journal to recover.
    IfFileExists "$HypoMuxSetupHelper" setupHelperStaged
    File /oname=${HYPOMUX_CPUI_SETUP_EXE} "${HYPOMUX_CPUI_STAGE_DIR}\${HYPOMUX_CPUI_SETUP_EXE}"
    setupHelperStaged:
FunctionEnd
!macroend
!insertmacro HypoMuxStagePayload ""
!insertmacro HypoMuxStagePayload "un."

Function StageSetupPayload
    ; The uninstaller only needs the headless recovery helper, not a duplicate
    ; archive of the CPUI binaries. Extracting the payload is deferred to the
    ; install section so the wizard opens at once.
    Call StageSetupHelper
    SetOutPath "$PLUGINSDIR\payload"
    File /oname=hypomux-ui.exe "${HYPOMUX_CPUI_STAGE_DIR}\hypomux-ui.exe"
    File /oname=hypomux-backend.exe "${HYPOMUX_CPUI_STAGE_DIR}\hypomux-backend.exe"
    File /oname=hypomux-engine.exe "${HYPOMUX_CPUI_STAGE_DIR}\bin\hypomux-engine.exe"
    File /oname=sing-box.exe "${HYPOMUX_CPUI_STAGE_DIR}\bin\sing-box.exe"
    File /oname=wintun.dll "${HYPOMUX_CPUI_STAGE_DIR}\bin\wintun.dll"
FunctionEnd

Function RecoverInterruptedSetup
    ; Begin always recovers first, so a completed journal can wait for it.
    ; Only an unfinished one must roll back here, before the previous
    ; InstallLocation is read from the registry it may restore. Anything that
    ; cannot be read as completed falls back to the helper.
    !if "${WAILS_INSTALL_SCOPE}" == "user"
        StrCpy $0 "$LOCALAPPDATA\HypoMux\SetupTransaction\journal.json"
    !else
        StrCpy $0 "$APPDATA\HypoMux\SetupTransaction\journal.json"
    !endif
    IfFileExists "$0.new" recoverInterrupted
    IfFileExists "$0" 0 recoverDone
    ClearErrors
    FileOpen $1 "$0" r
    IfErrors recoverInterrupted
    ; json.MarshalIndent writes "{", "Version", then "Phase" on line three.
    FileRead $1 $2
    FileRead $1 $2
    FileRead $1 $2
    FileClose $1
    ${If} $2 == `  "Phase": "committed",$\n`
    ${OrIf} $2 == `  "Phase": "rolled-back",$\n`
        Goto recoverDone
    ${EndIf}
    recoverInterrupted:
    Call StageSetupHelper
    StrCpy $HypoMuxSetupOperation "recover"
    Call RunSetupTransaction
    recoverDone:
FunctionEnd

Function LogSetupFailure
    Push $2
    ; A stale error flag from an earlier command must not suppress the log.
    ClearErrors
    FileOpen $2 "$HypoMuxSetupLog" a
    IfErrors setupLogDone
    FileWriteUTF16LE $2 "Stage: $HypoMuxSetupOperation; result: $0$\r$\n$1$\r$\n"
    FileClose $2
    setupLogDone:
    Pop $2
FunctionEnd

Function RollbackSetupTransaction
    ${If} $HypoMuxSetupActive != "1"
        Return
    ${EndIf}
    Push $0
    Push $1
    Push $2
    GetErrorLevel $2
    Push $2
    Call LogSetupFailure
    ; Clear before invoking recovery to avoid recursive error callbacks.
    StrCpy $HypoMuxSetupActive "0"
    nsExec::ExecToStack /TIMEOUT=120000 '"$HypoMuxSetupHelper" rollback --scope ${WAILS_INSTALL_SCOPE} --layout cpui'
    Pop $0
    Pop $1
    DetailPrint "$1"
    ${If} $0 != 0
        IfSilent rollbackReportDone
        MessageBox MB_OK|MB_ICONSTOP "Recovery incomplete ($0). Backups and report are retained in HypoMux\SetupTransaction under ProgramData (machine) or LocalAppData (user).$\r$\n$1"
    ${EndIf}
    rollbackReportDone:
    Pop $2
    SetErrorLevel $2
    Pop $2
    Pop $1
    Pop $0
FunctionEnd

Function RunSetupTransaction
    DetailPrint "Setup: $HypoMuxSetupOperation"
    nsExec::ExecToStack /TIMEOUT=180000 '"$HypoMuxSetupHelper" $HypoMuxSetupOperation --scope ${WAILS_INSTALL_SCOPE} --layout cpui --install-dir "$INSTDIR\." --payload "$PLUGINSDIR\payload" --payload-sha256 "${HYPOMUX_PAYLOAD_SHA256}"'
    Pop $0
    Pop $1
    DetailPrint "$1"
    ${If} $0 != 0
        Call LogSetupFailure
        IfSilent setupFailureSilent
        MessageBox MB_OK|MB_ICONSTOP "Setup $HypoMuxSetupOperation failed ($0).$\r$\n$1"
        setupFailureSilent:
        Call RollbackSetupTransaction
        SetErrorLevel 70
        Abort
    ${EndIf}
FunctionEnd

Function .onInstFailed
    Call RollbackSetupTransaction
FunctionEnd

!macro HypoMuxWriteRegistration
    WriteUninstaller "$INSTDIR\uninstall.exe"
    IfErrors registrationFailed
    WriteRegStr SHELL_CONTEXT "${UNINST_KEY}" "Publisher" "${INFO_COMPANYNAME}"
    WriteRegStr SHELL_CONTEXT "${UNINST_KEY}" "DisplayName" "${INFO_PRODUCTNAME}"
    WriteRegStr SHELL_CONTEXT "${UNINST_KEY}" "DisplayVersion" "${INFO_PRODUCTVERSION}"
    WriteRegStr SHELL_CONTEXT "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${PRODUCT_EXECUTABLE}"
    WriteRegStr SHELL_CONTEXT "${UNINST_KEY}" "UninstallString" '$\"$INSTDIR\uninstall.exe$\"'
    WriteRegStr SHELL_CONTEXT "${UNINST_KEY}" "QuietUninstallString" '$\"$INSTDIR\uninstall.exe$\" /S'
    IfErrors registrationFailed
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    IfErrors registrationFailed
    WriteRegDWORD SHELL_CONTEXT "${UNINST_KEY}" "EstimatedSize" $0
    IfErrors registrationFailed
!macroend

Section
    !insertmacro wails.setShellContext
    Call StageSetupPayload
    Call DetermineInstallPathChange
    ; Snapshot files and registrations BEFORE stopping anything. The helper
    ; stages and hashes every payload before mutation.
    StrCpy $HypoMuxSetupOperation "begin"
    Call RunSetupTransaction
    StrCpy $HypoMuxSetupActive "1"
    Call CloseRunningHypoMux
    !if "${WAILS_INSTALL_SCOPE}" != "user"
        Call StopCoreServiceForUpgrade
    !endif
    Call RecoverPreviousInstallation
    Call RecoverLegacyV22Network
    Call RecoverCPUIInstallations
    Call StopCoreProcessesForUpgrade

    StrCpy $HypoMuxSetupOperation "apply"
    Call RunSetupTransaction
    SetOutPath $INSTDIR
    !if "${WAILS_INSTALL_SCOPE}" != "user"
        ; Register the protected Core Service pinned to hypomux-ui.exe and its
        ; sibling hypomux-backend.exe (the actual Core pipe client). Running
        ; the backend self-test verifies the authenticated service handshake
        ; and engine health before the installation commits.
        StrCpy $HypoMuxSetupOperation "install-service"
        DetailPrint "$(CoreServiceInstalling)"
        nsExec::ExecToStack /TIMEOUT=60000 '"${HYPOMUX_PROTECTED_CORE_BIN}\hypomux-engine.exe" install-service --desktop "$INSTDIR\hypomux-ui.exe"'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
            SetErrorLevel 72
            Abort "$(CoreServiceInstallFailed)"
        ${EndIf}
        StrCpy $HypoMuxSetupOperation "health-check"
        nsExec::ExecToStack /TIMEOUT=45000 '"$INSTDIR\hypomux-backend.exe" --core-service-self-test'
        Pop $0
        Pop $1
        ${If} $0 != 0
            DetailPrint "$1"
            Call RollbackSetupTransaction
            SetErrorLevel 73
            Abort "Core health check failed. See HypoMux\SetupTransaction\setup.log."
        ${EndIf}
        DetailPrint "$(CoreServiceInstalled)"
    !endif

    ClearErrors
    CreateShortcut "$SMPROGRAMS\${INFO_PRODUCTNAME}.lnk" "$INSTDIR\${PRODUCT_EXECUTABLE}"
    CreateShortCut "$DESKTOP\${INFO_PRODUCTNAME}.lnk" "$INSTDIR\${PRODUCT_EXECUTABLE}"
    IfErrors registrationFailed
    !insertmacro wails.associateFiles
    !insertmacro wails.associateCustomProtocols
    !insertmacro HypoMuxWriteRegistration
    !if "${WAILS_INSTALL_SCOPE}" == "user"
        WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
    !else
        WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
    !endif
    IfErrors registrationFailed
    StrCpy $HypoMuxSetupOperation "commit"
    Call RunSetupTransaction
    StrCpy $HypoMuxSetupActive "0"
    Call RemoveLegacyInstallations
    Call RemovePreviousInstallation
    ; In-place Wails -> CPUI migration: delete only exact legacy owned files
    ; after the new CPUI payload is committed. Never recursively delete $INSTDIR.
    Delete "$INSTDIR\hypomux.exe"
    Delete "$INSTDIR\bin\libcronet.dll"
    Call RemoveLegacyAutostartTask
    Call RestoreAutostart
    Goto installationDone
    registrationFailed:
    Call RollbackSetupTransaction
    SetErrorLevel 74
    Abort "Could not register HypoMux."
    installationDone:
    SetErrorLevel 0
SectionEnd

Section "uninstall"
    !insertmacro wails.setShellContext

    Call un.RemoveLegacyAutostartTask

    ; Stop the ordinary-permission UI and headless backend first, then recover
    ; the current user's proxy snapshot and the machine-owned TUN state before
    ; files disappear. Only exact HypoMux-owned image names are terminated.
    nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\taskkill.exe" /IM "hypomux-ui.exe" /T /F'
    Pop $0
    nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\taskkill.exe" /IM "hypomux-backend.exe" /T /F'
    Pop $0
    nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\taskkill.exe" /IM "hypomux.exe" /T /F'
    Pop $0
    !if "${WAILS_INSTALL_SCOPE}" != "user"
        SetRegView 64
        DetailPrint "$(CoreServiceRemoving)"
        IfFileExists "${HYPOMUX_PROTECTED_CORE_BIN}\hypomux-engine.exe" 0 serviceRemoveWithAppCore
            StrCpy $2 "${HYPOMUX_PROTECTED_CORE_BIN}\hypomux-engine.exe"
            Goto serviceRemoveInvoke
        serviceRemoveWithAppCore:
        IfFileExists "$INSTDIR\bin\hypomux-engine.exe" 0 serviceRemoveRaw
            StrCpy $2 "$INSTDIR\bin\hypomux-engine.exe"
        serviceRemoveInvoke:
            nsExec::ExecToStack /TIMEOUT=60000 '"$2" remove-service'
            Pop $0
            Pop $1
            ${If} $0 != 0
                DetailPrint "$1"
                Abort "$(CoreServiceRemoveFailed) $0"
            ${EndIf}
            Goto serviceRemoved
        serviceRemoveRaw:
            ; If security software removed both Core copies, remove the exact
            ; application-owned service registration without depending on them.
            nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\sc.exe" query "${HYPOMUX_CORE_SERVICE}"'
            Pop $0
            ${If} $0 == 0
                nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\sc.exe" stop "${HYPOMUX_CORE_SERVICE}"'
                Pop $1
                nsExec::Exec /TIMEOUT=15000 '"$SYSDIR\sc.exe" delete "${HYPOMUX_CORE_SERVICE}"'
                Pop $0
                ${If} $0 != 0
                ${AndIf} $0 != 1060
                ${AndIf} $0 != 1072
                    Abort "$(CoreServiceRemoveFailed) $0"
                ${EndIf}
            ${EndIf}
            DeleteRegKey HKLM "${HYPOMUX_CORE_POLICY_KEY}"
        serviceRemoved:
        DetailPrint "$(CoreServiceRemoved)"
        Delete "${HYPOMUX_PROTECTED_CORE_BIN}\libcronet.dll"
        Delete "${HYPOMUX_PROTECTED_CORE_BIN}\wintun.dll"
        Delete "${HYPOMUX_PROTECTED_CORE_BIN}\sing-box.exe"
        Delete "${HYPOMUX_PROTECTED_CORE_BIN}\hypomux-engine.exe"
        RMDir "${HYPOMUX_PROTECTED_CORE_BIN}"
        RMDir "${HYPOMUX_PROTECTED_CORE_ROOT}"
        RMDir "$APPDATA\HypoMux"
        Delete "$APPDATA\HypoMuxCoreRuntime\tun-config-*.json"
        RMDir "$APPDATA\HypoMuxCoreRuntime"
    !endif
    ; Plug-in calls expand to several instructions, so use labels rather than
    ; relative jumps around them.
    IfFileExists "$INSTDIR\bin\hypomux-engine.exe" 0 unCoreRecoverDone
        nsExec::ExecToLog /TIMEOUT=60000 '"$INSTDIR\bin\hypomux-engine.exe" recover'
    unCoreRecoverDone:
    IfFileExists "$INSTDIR\hypomux-backend.exe" 0 unBackendRecoverDone
        nsExec::ExecToLog /TIMEOUT=60000 '"$INSTDIR\hypomux-backend.exe" --recover-network'
    unBackendRecoverDone:
    IfFileExists "$INSTDIR\hypomux.exe" 0 unNetworkRecoverDone
        nsExec::ExecToLog /TIMEOUT=60000 '"$INSTDIR\hypomux.exe" --recover-network'
    unNetworkRecoverDone:

    ; Device-local settings under %USERPROFILE%\.hypomux are deliberately retained
    ; for reinstall/rollback. Autostart, shortcuts, firewall rules and installed
    ; files are application-owned and are removed.
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "HypoMux"

    ; Remove the optional, user-approved NAT detection UDP reply rule.
    nsExec::ExecToLog /TIMEOUT=15000 '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="HypoMux NAT Type Detection" program="$INSTDIR\${PRODUCT_EXECUTABLE}"'
    nsExec::ExecToLog /TIMEOUT=15000 '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name="HypoMux NAT Type Detection" program="$INSTDIR\hypomux.exe"'

    Delete "$SMPROGRAMS\${INFO_PRODUCTNAME}.lnk"
    Delete "$DESKTOP\${INFO_PRODUCTNAME}.lnk"

    !insertmacro wails.unassociateFiles
    !insertmacro wails.unassociateCustomProtocols

    !insertmacro wails.deleteUninstaller

    Delete "$INSTDIR\bin\libcronet.dll"
    Delete "$INSTDIR\bin\wintun.dll"
    Delete "$INSTDIR\bin\sing-box.exe"
    Delete "$INSTDIR\bin\hypomux-engine.exe"
    RMDir "$INSTDIR\bin"
    Delete "$INSTDIR\hypomux-ui.exe"
    Delete "$INSTDIR\hypomux-backend.exe"
    Delete "$INSTDIR\hypomux.exe"
    RMDir "$INSTDIR"
SectionEnd
