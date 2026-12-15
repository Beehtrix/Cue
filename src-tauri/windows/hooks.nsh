; Extra uninstall step for the Tauri NSIS installer (see bundle.windows.nsis.installerHooks in tauri.conf.json).
;
; The built-in "Delete the application data" checkbox removes the settings and tutorials folders but not the API key,
; which lives in Windows Credential Manager. Remove it under the same condition (box ticked, and not an update), so
; reinstalling or updating never loses the key.
; The target name must match KEY_TARGET in src-tauri/src/ctl.rs (a unit test checks this).
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    nsExec::Exec '"$SYSDIR\cmdkey.exe" /delete:Cue/llm-api-key'
    Pop $0
  ${EndIf}
!macroend
