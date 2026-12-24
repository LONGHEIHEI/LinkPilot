; InstallDirRegKey reads the default (32-bit) view before .onInit and ignores
; SetRegView. Our uninstaller writes InstallLocation in the 64-bit view.
; .onInit reads only canonical LinkPilot uninstall keys into
; LinkPilotPreviousInstallDir before this call.
Function LinkPilotInitializeInstallDir
    ; With InstallDir empty and no InstallDirRegKey, only /D= can prefill this.
    ; Run once in .onInit so returning to the directory page keeps user edits.
    ${If} $INSTDIR != ""
        Return
    ${EndIf}
    ${If} $LinkPilotPreviousInstallDir != ""
        StrCpy $INSTDIR "$LinkPilotPreviousInstallDir"
        Return
    ${EndIf}
    !if "${WAILS_INSTALL_SCOPE}" == "user"
        StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${INFO_PRODUCTNAME}"
    !else
        StrCpy $INSTDIR "$PROGRAMFILES64\${INFO_PRODUCTNAME}"
    !endif
FunctionEnd

; Call after .onInit has read LinkPilotPreviousInstallDir and recorded whether
; /D= prefilled $INSTDIR in LinkPilotExplicitInstallDir. Registered upgrades
; without an explicit directory run silently (no wizard or language dialog);
; fresh installs and explicit /D= selections keep the normal wizard unless /S
; was supplied. This function only enables silent mode and never disables it.
Function LinkPilotApplyInstallMode
    ${If} $LinkPilotExplicitInstallDir != "1"
    ${AndIf} $LinkPilotPreviousInstallDir != ""
        SetSilent silent
    ${EndIf}
FunctionEnd
