Unicode true
SetCompressor /SOLID lzma
SetCompressorDictSize 64

!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef STAGE
  !define STAGE "..\dist\NovaPlay-win-x64"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\NovaPlay-Setup-${VERSION}-x64.exe"
!endif
!ifndef STAGE_SIZE_KB
  !define STAGE_SIZE_KB 0
!endif

!ifndef UNINSTALL_KEY
  !define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\NovaPlay"
!endif
!ifndef APP_REG_KEY
  !define APP_REG_KEY "Software\NovaPlay"
!endif
!ifndef APP_DISPLAY_NAME
  !define APP_DISPLAY_NAME "NovaPlay"
!endif
!ifndef SHORTCUT_NAME
  !define SHORTCUT_NAME "NovaPlay"
!endif
!ifndef EXE_NAME
  !define EXE_NAME "novaplay.exe"
!endif

; NovaPlay owns this marker and installer directory only.
!define MARKER ".novaplay-install"

!macro StopRunningNovaPlay
  ; Close gracefully first, then make sure a stuck instance cannot keep
  ; novaplay.exe or the bundled mpv files locked.
  nsExec::ExecToStack '"$SYSDIR\taskkill.exe" /IM ${EXE_NAME} /T'
  Pop $0
  Pop $1
  Sleep 1200
  nsExec::ExecToStack '"$SYSDIR\taskkill.exe" /IM ${EXE_NAME} /T /F'
  Pop $0
  Pop $1
  Sleep 400
!macroend

!macro ValidateInstallDir
  IfFileExists "$INSTDIR\${MARKER}" novaplaynext_installdir_ok
  IfFileExists "$INSTDIR\novaplay.exe" novaplaynext_installdir_ok
  IfFileExists "$INSTDIR\*.*" novaplaynext_installdir_conflict novaplaynext_installdir_ok
novaplaynext_installdir_conflict:
  MessageBox MB_OK|MB_ICONSTOP "所选安装文件夹不是空的，也没有已有的 NovaPlay 安装。$\r$\n$\r$\n$INSTDIR$\r$\n$\r$\n为避免卸载时误删其他文件，请选择一个空文件夹或单独的 NovaPlay 子文件夹。" /SD IDOK
  Abort
novaplaynext_installdir_ok:
!macroend

Name "${APP_DISPLAY_NAME} ${VERSION}"
Caption "安装 ${APP_DISPLAY_NAME} ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\NovaPlay"
InstallDirRegKey HKCU "${APP_REG_KEY}" "InstallDir"
RequestExecutionLevel user

!define MUI_ABORTWARNING
!define MUI_ICON "app.ico"
!define MUI_UNICON "app.ico"
Icon "app.ico"
UninstallIcon "app.ico"
!define MUI_WELCOMEPAGE_TITLE "安装 NovaPlay ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "NovaPlay 是全新的 Rust + GPUI 本地影视播放器：网盘 / 直链优先，磁力兜底。$\r$\n$\r$\n可使用自己的目录浏览夸克 / 百度网盘、搜索云分享与磁力来源，并在内置 mpv 中播放。默认安装到当前用户目录，无需管理员权限；也可以点「浏览」选择其它你有写权限的文件夹。$\r$\n$\r$\n安装不会删除已有数据；首次启动会把旧客户端的数据复制到 %LOCALAPPDATA%\NovaPlay。"
!define MUI_DIRECTORYPAGE_TEXT_TOP "请选择 NovaPlay 的安装位置。默认是当前用户目录；可点「浏览」选其它位置。卸载时只移除 NovaPlay 自己安装的文件。"
!define MUI_FINISHPAGE_RUN "$INSTDIR\novaplay.exe"
!define MUI_FINISHPAGE_RUN_TEXT "启动 NovaPlay"
!define MUI_FINISHPAGE_LINK "项目说明（README）"
!define MUI_FINISHPAGE_LINK_LOCATION "$INSTDIR\README.md"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "NovaPlay"
VIAddVersionKey "FileDescription" "NovaPlay Windows 安装程序"
VIAddVersionKey "FileVersion" "${VERSION}.0"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "NovaPlay contributors"
VIAddVersionKey "LegalCopyright" "GPL-3.0"

Section "NovaPlay 主程序" SecCore
  SectionIn RO
  !insertmacro ValidateInstallDir
  !insertmacro StopRunningNovaPlay
  SetOutPath "$INSTDIR"
  CreateDirectory "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "${APP_REG_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_DISPLAY_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "NovaPlay contributors"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\novaplay.exe,0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Comments" "NovaPlay — Rust + GPUI 本地影视播放器，网盘 / 直链优先、磁力兜底"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" ${STAGE_SIZE_KB}
SectionEnd

Section "桌面快捷方式" SecDesktop
  CreateShortcut "$DESKTOP\${SHORTCUT_NAME}.lnk" "$INSTDIR\novaplay.exe" "" "$INSTDIR\app.ico" 0
SectionEnd

Section "开始菜单快捷方式" SecStartMenu
  CreateDirectory "$SMPROGRAMS\${SHORTCUT_NAME}"
  CreateShortcut "$SMPROGRAMS\${SHORTCUT_NAME}\${SHORTCUT_NAME}.lnk" "$INSTDIR\novaplay.exe" "" "$INSTDIR\app.ico" 0
  CreateShortcut "$SMPROGRAMS\${SHORTCUT_NAME}\卸载 ${SHORTCUT_NAME}.lnk" "$INSTDIR\Uninstall.exe"
SectionEnd

Section "复制程序文件" SecFiles
  SectionIn RO
  SetOutPath "$INSTDIR"
  File /r "${STAGE}\*.*"
  FileOpen $0 "$INSTDIR\${MARKER}" w
  FileWrite $0 "NovaPlay ${VERSION}$\r$\n"
  FileClose $0
SectionEnd

Section "Uninstall"
  !insertmacro StopRunningNovaPlay

  ; Deliberately never delete %LOCALAPPDATA%\NovaPlay: it holds the user's
  ; sessions, history and settings.
  Delete "$DESKTOP\${SHORTCUT_NAME}.lnk"
  Delete "$SMPROGRAMS\${SHORTCUT_NAME}\${SHORTCUT_NAME}.lnk"
  Delete "$SMPROGRAMS\${SHORTCUT_NAME}\卸载 ${SHORTCUT_NAME}.lnk"
  RMDir "$SMPROGRAMS\${SHORTCUT_NAME}"

  ; Only recursively remove a folder that this installer owns.
  IfFileExists "$INSTDIR\${MARKER}" novaplaynext_un_remove_installdir
  IfFileExists "$INSTDIR\novaplay.exe" novaplaynext_un_remove_installdir
  Goto novaplaynext_un_after_installdir
novaplaynext_un_remove_installdir:
  RMDir /r "$INSTDIR"
novaplaynext_un_after_installdir:

  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${APP_REG_KEY}"
SectionEnd
