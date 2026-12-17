; Clone Studio's hooks into Tauri's NSIS installer (`bundle.windows.nsis.installerHooks`).
;
; A per-machine setup (`installMode: perMachine`, run elevated) makes the
; machine's shared models folder, %ProgramData%\CloneStudio\models, gives
; the local Users group (SID S-1-5-32-545, any language) modify rights on it
; so a model one account downloaded can be updated or removed by another,
; and leaves a marker beside the program that tells the app it was installed
; for every account (`models_folder::MACHINE_MARKER`). The per-user setup
; does none of this.
;
; The uninstaller deletes the shared folder only when its own check box is
; ticked (the per-machine uninstaller's second box, unticked by default,
; `windows/installer.nsi`): other accounts use it. When "delete the app data"
; is ticked, it first removes the links the data folder holds to the heavy
; folders (directory junctions), so the recursive deletion of the data folder
; can never reach the shared folder or a models folder of the user's own.

!macro NSIS_HOOK_POSTINSTALL
  !if "${INSTALLMODE}" == "perMachine"
    Push $0
    Push $1
    ReadEnvStr $0 PROGRAMDATA
    ${If} $0 != ""
      CreateDirectory "$0\CloneStudio\models"
      nsExec::Exec 'icacls "$0\CloneStudio\models" /grant *S-1-5-32-545:(OI)(CI)M /Q'
      Pop $1
      FileOpen $1 "$INSTDIR\machine-install" w
      FileClose $1
    ${EndIf}
    Pop $1
    Pop $0
  !endif
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !if "${INSTALLMODE}" == "perMachine"
    Delete "$INSTDIR\machine-install"
  !endif
  ${If} $DeleteAppDataCheckboxState = 1
  ${OrIf} $DeleteSharedModelsCheckboxState = 1
    SetShellVarContext current
    ; RMDir without /r removes a junction itself, never what it points to;
    ; on a real folder with files in it, it does nothing.
    RMDir "$LOCALAPPDATA\${BUNDLEID}\models"
    RMDir "$LOCALAPPDATA\${BUNDLEID}\python-envs"
    RMDir "$LOCALAPPDATA\${BUNDLEID}\runtimes"
    RMDir "$LOCALAPPDATA\${BUNDLEID}\cache"
    RMDir "$LOCALAPPDATA\${BUNDLEID}\bin"
    !if "${INSTALLMODE}" == "perMachine"
      SetShellVarContext all
    !endif
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; The shared models folder, only when its box was ticked and not on an
  ; update (an update runs the uninstaller with /UPDATE and no page).
  !if "${INSTALLMODE}" == "perMachine"
    ${If} $DeleteSharedModelsCheckboxState = 1
    ${AndIf} $UpdateMode <> 1
      Push $0
      ReadEnvStr $0 PROGRAMDATA
      ${If} $0 != ""
        RMDir /r "$0\CloneStudio"
      ${EndIf}
      Pop $0
    ${EndIf}
  !endif
!macroend
