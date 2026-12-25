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
Caption "Ninix 安装程序"
UninstallCaption "卸载 Ninix"
BrandingText "Ninix"
SetFont "Microsoft YaHei UI" 9
ManifestDPIAware true
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\${APP_ID}"
VIProductVersion "${NUMERIC_VERSION}"
VIAddVersionKey /LANG=1033 "ProductName" "Ninix"
VIAddVersionKey /LANG=1033 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=1033 "FileDescription" "Ninix Setup"
VIAddVersionKey /LANG=1033 "LegalCopyright" "Ninix contributors"

!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_HEADER_TEXT "卸载 Ninix"
!define MUI_PAGE_HEADER_SUBTEXT "将移除启动器和安装时创建的开始菜单快捷方式。"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "配置、用户数据和已下载的游戏都会保留。"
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
  StrCpy $1 ""
  ReadRegStr $0 HKCU "${UNINSTALL_KEY}" "InstallLocation"
  ${If} $0 != ""
    StrCpy $INSTDIR $0
    ReadRegStr $1 HKCU "${UNINSTALL_KEY}" "DisplayVersion"
    StrCmp $1 "" 0 +2
    StrCpy $1 "已安装"
  ${EndIf}
  ; 交互模式使用安装包自带的 GPUI，在临时目录运行，不读取用户数据。
  ; 用户确认后由同一份安装包以 /S 写入。静默安装本身不会请求关闭任何进程。
  IfSilent done
  InitPluginsDir
  File "/oname=$PLUGINSDIR\NinixSetup.exe" "Ninix.exe"
  System::Call 'kernel32::CopyFileW(w "$EXEPATH", w "$PLUGINSDIR\install.exe", i 1) i .r3'
  StrCmp $3 0 failed
  SetOutPath "$PLUGINSDIR"
  SectionGetSize 0 $2
  ClearErrors
  ExecWait '"$PLUGINSDIR\NinixSetup.exe" --ninix-setup "$INSTDIR\." "$1" "$2"' $3
  IfErrors failed
  SetErrorLevel $3
  Quit
  failed:
    MessageBox MB_ICONSTOP "无法打开安装界面，请检查临时目录的空间和权限。"
    SetErrorLevel 2
    Quit
  done:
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
    SetErrorLevel 3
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
      SetErrorLevel 4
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
