Unicode true
ManifestDPIAware true
RequestExecutionLevel user
SetCompressor /SOLID zlib
SetDatablockOptimize on
SetOverwrite on
ShowInstDetails nevershow
ShowUninstDetails nevershow

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"
!include "WinVer.nsh"

!ifdef PREVIEW
    !define APP "MAC Desktop 预览版"
    !define ID "MACDesktopNativePreview"
!else
    !define APP "MAC Desktop"
    !define ID "MACDesktopNative"
!endif
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${ID}"
!define EXE "mac-desktop.exe"
!define UNEXE "Uninstall MAC Desktop.exe"
!define ICON_PATH "..\..\DesktopKit\assets\desktop.ico"
!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"
!define MUI_ABORTWARNING
!define MUI_UNABORTWARNING
Name "${APP} ${VERSION}"
OutFile "${SETUP}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
BrandingText "MAC Desktop   |   Windows 11 x64"
VIProductVersion "${WIN_VERSION}"
VIAddVersionKey /LANG=2052 "ProductName" "${APP}"
VIAddVersionKey /LANG=2052 "ProductVersion" "${VERSION}"
VIAddVersionKey /LANG=2052 "FileVersion" "${VERSION}"
VIAddVersionKey /LANG=2052 "FileDescription" "MAC Desktop 安装程序"
VIAddVersionKey /LANG=2052 "LegalCopyright" "MAC Desktop contributors"
VIAddVersionKey /LANG=2052 "OriginalFilename" "MAC-Desktop-${VERSION}-Windows-x64-Setup.exe"

!define MUI_WELCOMEPAGE_TITLE "安装 MAC Desktop"
!define MUI_WELCOMEPAGE_TEXT "版本 ${VERSION}  ·  Windows 11 x64$\r$\n$\r$\n安装桌面、顶栏、Dock、文件管理器和活动监视器，仅供当前用户使用。$\r$\n$\r$\n安装不会修改开机启动项。启动新版前，请先退出原版 MAC UI 或正在运行的便携版。$\r$\n$\r$\n使用 Ctrl + Alt + Q 可退出 MAC Desktop，恢复 Windows 桌面。"
!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE CheckDirectory
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "MAC Desktop 已安装"
!define MUI_FINISHPAGE_TEXT "从开始菜单打开 MAC Desktop。请先退出原版 MAC UI 或旧版桌面，避免顶栏重叠。$\r$\n$\r$\nCtrl + Alt + S   打开设置$\r$\nCtrl + Alt + Q   退出并恢复 Windows 桌面"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_NOTCHECKED
!define MUI_FINISHPAGE_RUN_TEXT "立即启动 MAC Desktop"
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "创建桌面快捷方式"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION DesktopShortcut
!define MUI_FINISHPAGE_SHOWREADME_NOTCHECKED
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "将移除桌面、文件管理器、活动监视器及本安装版注册的右键菜单、快捷方式和登录项。个人设置、文件和独立安装的应用将保留。$\r$\n$\r$\n请先退出文件管理器和活动监视器，并用 Ctrl + Alt + Q 退出桌面。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH
!insertmacro MUI_LANGUAGE "SimpChinese"

Var PreviousDir
Var SetupLock

!macro Refuse Message
    MessageBox MB_OK|MB_ICONSTOP "${Message}" /SD IDOK
    SetErrorLevel 2
    Abort
!macroend

!macro LockInstaller
    System::Call 'kernel32::CreateMutexW(p 0,i 0,w "Local\MACDesktop.UserSetup")p.r0 ?e'
    Pop $1
    StrCpy $SetupLock $0
    ${If} $0 == 0
    ${OrIf} $1 == 183
        !insertmacro Refuse "已有一个安装或卸载程序正在运行，请稍后再试。"
    ${EndIf}
    SetShellVarContext current
    SetRegView 64
    SetOutPath "$TEMP"
!macroend

Function .onInit
    ${IfNot} ${RunningX64}
    ${OrIfNot} ${AtLeastBuild} 22000
        !insertmacro Refuse "本程序需要 Windows 11 x64。"
    ${EndIf}
    !insertmacro LockInstaller
    ReadRegStr $PreviousDir HKCU "${UNKEY}" "InstallLocation"
    ${If} $PreviousDir != ""
        StrCpy $INSTDIR $PreviousDir
    ${EndIf}
FunctionEnd

Function CheckDirectory
    ${GetRoot} "$INSTDIR" $0
    ${If} $0 == "$INSTDIR"
    ${OrIf} "$0\" == "$INSTDIR"
    ${OrIf} $0 == ""
        !insertmacro Refuse "请选择独立的应用文件夹。"
    ${EndIf}
    ${If} $PreviousDir != ""
        ${If} $INSTDIR != $PreviousDir
            !insertmacro Refuse "更新时请使用原安装目录。如需更改目录，请先卸载已安装的版本。"
        ${EndIf}
        IfFileExists "$INSTDIR\${UNEXE}" done
    ${EndIf}
    ; Never treat a portable copy or an unrelated application folder as our installation.
    FindFirst $0 $1 "$INSTDIR\*.*"
    ${DoWhile} $1 != ""
        ${If} $1 != "."
        ${AndIf} $1 != ".."
            FindClose $0
            !insertmacro Refuse "目标文件夹中已有文件。请选择空文件夹，保留现有应用和文件。"
        ${EndIf}
        FindNext $0 $1
    ${Loop}
    FindClose $0
done:
FunctionEnd

!macro CheckUnlocked File
    ${If} ${FileExists} "$INSTDIR\${File}"
        System::Call 'kernel32::CreateFileW(w "$INSTDIR\${File}",i 0x40000000,i 0,p 0,i 3,i 0,p 0)p.r0'
        ${If} $0 == -1
            !insertmacro Refuse "文件 ${File} 正在使用或不可写。请先退出此目录中的 MAC Desktop、文件管理器和活动监视器，确认文件夹可写后重试。"
        ${EndIf}
        System::Call 'kernel32::CloseHandle(p r0)'
    ${EndIf}
!macroend

Function DesktopShortcut
    IfFileExists "$DESKTOP\${APP}.lnk" done
    SetOutPath "$INSTDIR"
    ClearErrors
    CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}"
    IfErrors done
    WriteRegDWORD HKCU "${UNKEY}" "DesktopShortcut" 1
done:
FunctionEnd

Section "MAC Desktop"
    Call CheckDirectory
    !insertmacro CheckUnlocked "${EXE}"
    !insertmacro CheckUnlocked "desktop-files.exe"
    !insertmacro CheckUnlocked "desktop-activity.exe"
    !insertmacro CheckUnlocked "${UNEXE}"
    SetOutPath "$INSTDIR"
    File /r "${PAYLOAD}\*.*"
    SetOutPath "$INSTDIR"
    ClearErrors
    WriteUninstaller "$INSTDIR\${UNEXE}"
    IfErrors fail
    WriteRegStr HKCU "${UNKEY}" "DisplayName" "${APP}"
    WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
    WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\${UNEXE}"'
    WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\${UNEXE}" /S'
    WriteRegDWORD HKCU "${UNKEY}" "EstimatedSize" ${SIZE_KB}
    WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
    IfErrors fail
    IfFileExists "$SMPROGRAMS\${APP}.lnk" done
    ClearErrors
    CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"
    IfErrors fail
    WriteRegDWORD HKCU "${UNKEY}" "MenuShortcut" 1
    Goto done
fail:
    !insertmacro Refuse "安装未完成。请检查当前用户的文件夹权限和剩余空间，然后重试。"
done:
SectionEnd

Function un.onInit
    !insertmacro LockInstaller
    ReadRegStr $PreviousDir HKCU "${UNKEY}" "InstallLocation"
    ${If} $PreviousDir == ""
    ${OrIf} $PreviousDir != $INSTDIR
        !insertmacro Refuse "安装位置与记录不符。请从 Windows 设置中的“已安装的应用”卸载。"
    ${EndIf}
FunctionEnd

Section "Uninstall"
    !insertmacro CheckUnlocked "${EXE}"
    !insertmacro CheckUnlocked "desktop-files.exe"
    !insertmacro CheckUnlocked "desktop-activity.exe"
    SetOutPath "$TEMP"
    ; Each tool verifies the saved executable path. Never remove bindings
    ; left by a standalone copy, or strand the default folder action.
    ${If} ${FileExists} "$INSTDIR\desktop-files.exe"
        ClearErrors
        ExecWait '"$INSTDIR\desktop-files.exe" --remove-folder-menu' $0
        ${If} ${Errors}
        ${OrIf} $0 != 0
            !insertmacro Refuse "未能还原文件夹打开方式。请在文件管理器的系统集成中检查并关闭本副本的菜单，然后重试。"
        ${EndIf}
    ${EndIf}
    ${If} ${FileExists} "$INSTDIR\desktop-activity.exe"
        ClearErrors
        ExecWait '"$INSTDIR\desktop-activity.exe" --remove-login' $0
        ${If} ${Errors}
        ${OrIf} $0 != 0
            !insertmacro Refuse "未能移除活动监视器登录项。请检查该程序的启动设置，然后重试。"
        ${EndIf}
    ${EndIf}
    ; Only delete known files from this package. Preserve all user-created files.
    !include "${REMOVE_FILES}"
    ReadRegDWORD $0 HKCU "${UNKEY}" "DesktopShortcut"
    ${If} $0 == 1
        Delete "$DESKTOP\${APP}.lnk"
    ${EndIf}
    ReadRegDWORD $0 HKCU "${UNKEY}" "MenuShortcut"
    ${If} $0 == 1
        Delete "$SMPROGRAMS\${APP}.lnk"
    ${EndIf}
    ; A portable copy may own the same value. Match the entire quoted command.
    ReadRegStr $0 HKCU "${RUNKEY}" "MAC Desktop"
    StrCpy $1 '"$INSTDIR\${EXE}"'
    ${If} $0 S== $1
        DeleteRegValue HKCU "${RUNKEY}" "MAC Desktop"
    ${EndIf}
    Delete "$INSTDIR\${UNEXE}"
    DeleteRegKey HKCU "${UNKEY}"
    RMDir "$INSTDIR"
SectionEnd
