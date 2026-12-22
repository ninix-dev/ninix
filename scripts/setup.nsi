Unicode true
RequestExecutionLevel user
SetCompressor zlib
!include "MUI2.nsh"
!include "x64.nsh"
!include "${PAYLOAD}"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP_ID}"
!define SHORTCUT "$SMPROGRAMS\${APP_ID}.lnk"
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
Name "Ninix ${VERSION}"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${APP_ID}"
VIProductVersion "${NUMERIC_VERSION}"
VIAddVersionKey /LANG=1033 "ProductName" "Ninix"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "FileDescription" "Ninix Setup"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Ninix contributors"

!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckDirectory
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\Ninix.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Ninix 需要 64 位 Windows。" /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
  SetRegView 64
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $0 != ""
    StrCpy $INSTDIR $0
  ${EndIf}
FunctionEnd

; 升级沿用登记目录。重新安装时允许目录中保留 Ninix 的配置和数据。
Function CheckDirectory
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $0 != ""
    StrCmp $INSTDIR $0 done
    MessageBox MB_ICONSTOP "已安装到 $0。请在原目录更新，或先卸载旧版本。" /SD IDOK
    Abort
  ${EndIf}
  FindFirst $0 $1 "$INSTDIR\*"
  loop:
    StrCmp $1 "" empty
    StrCmp $1 "." next
    StrCmp $1 ".." next
    StrCmp $1 "config.ini" next
    StrCmp $1 "data" next
    StrCmp $1 "cache" next
    StrCmp $1 "logs" next
    FindClose $0
    MessageBox MB_ICONSTOP "此目录已有文件，请选择一个空目录。便携版可在原目录解压 ZIP 更新。" /SD IDOK
    Abort
  next:
    FindNext $0 $1
    Goto loop
  empty:
    FindClose $0
  done:
FunctionEnd

; 写入或移除前检查两个程序，避免只替换其中一个。
!macro RequireClosed filename
  ${If} ${FileExists} "$INSTDIR\${filename}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${filename}" a
    ${If} ${Errors}
      MessageBox MB_ICONSTOP "无法修改 ${filename}。请退出 Ninix（包括系统托盘），并检查目录权限后重试。" /SD IDOK
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Section
  Call CheckDirectory
  !insertmacro RequireClosed "Ninix.exe"
  !insertmacro RequireClosed "ninix-install.exe"
  !insertmacro InstallFiles
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  ; 保留用户可能已为便携版创建的同名快捷方式。
  ${IfNot} ${FileExists} "${SHORTCUT}"
    CreateShortCut "${SHORTCUT}" "$INSTDIR\Ninix.exe"
    WriteRegDWORD HKCU "${UNINSTALL_KEY}" "StartMenuShortcut" 1
  ${EndIf}
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Ninix"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\Ninix.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetRegView 64
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $0 != $INSTDIR
    MessageBox MB_ICONSTOP "无法确认 Ninix 的安装位置，已取消卸载。" /SD IDOK
    Abort
  ${EndIf}
  !insertmacro RequireClosed "Ninix.exe"
  !insertmacro RequireClosed "ninix-install.exe"
  ; 仅删除清单中的程序文件。保留配置、用户数据和非空目录。
  !insertmacro RemoveFiles
  Delete "$INSTDIR\Uninstall.exe"
  ReadRegDWORD $0 HKCU "${UNINSTALL_KEY}" "StartMenuShortcut"
  ${If} $0 == 1
    Delete "${SHORTCUT}"
  ${EndIf}
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  RMDir "$INSTDIR"
SectionEnd
