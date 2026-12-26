; What the app itself adds to Windows, removed together with it. An entry that points somewhere
; else belongs to a portable copy and stays.

!macro RemoveContextMenu TARGET
  ReadRegStr $0 HKCU "Software\Classes\${TARGET}\shell\xnzTools\command" ""
  ${If} $0 == '"$INSTDIR\${MAINBINARYNAME}.exe" --open "%1"'
    DeleteRegKey HKCU "Software\Classes\${TARGET}\shell\xnzTools"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro RemoveContextMenu "*"
    !insertmacro RemoveContextMenu "Directory"
    !insertmacro IsShortcutTarget "$SENDTO\xnzTools.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $0
    ${If} $0 = 1
      Delete "$SENDTO\xnzTools.lnk"
    ${EndIf}
  ${EndIf}
!macroend

; "Delete the application data" covers the folder the app really uses (crates/core/src/env.rs).
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    SetShellVarContext current
    RmDir /r "$APPDATA\xnzTools"
  ${EndIf}
!macroend
