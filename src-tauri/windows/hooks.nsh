; Installer hooks (tauri.conf.json: bundle.windows.nsis.installerHooks).

; Uninstalled for good (not an update): Windows is no longer told to start the app at sign-in (main.rs: startup).
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Cheevio"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "Cheevio"
  ${EndIf}
!macroend
