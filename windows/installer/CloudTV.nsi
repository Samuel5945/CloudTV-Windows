Unicode true
SetCompressor /SOLID lzma
SetCompressorDictSize 64

!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.7.0"
!endif
!ifndef STAGE
  !define STAGE "..\dist\CloudTv-win-x64"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\CloudTV-Setup-${VERSION}-x64.exe"
!endif
!ifndef STAGE_SIZE_KB
  !define STAGE_SIZE_KB 0
!endif

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\CloudTV"
!define APP_REG_KEY "Software\CloudTV"

Name "CloudTV ${VERSION}"
Caption "安装 CloudTV ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\CloudTV"
InstallDirRegKey HKCU "${APP_REG_KEY}" "InstallDir"
RequestExecutionLevel user

!define MUI_ABORTWARNING
!define MUI_ICON "..\CloudTv.Desktop\Assets\app.ico"
!define MUI_UNICON "..\CloudTv.Desktop\Assets\app.ico"
Icon "..\CloudTv.Desktop\Assets\app.ico"
UninstallIcon "..\CloudTv.Desktop\Assets\app.ico"
!define MUI_WELCOMEPAGE_TITLE "安装 CloudTV ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "CloudTV for Windows 是一款 TMDB 搜索、磁力 P2P 流媒体、夸克 / 百度网盘播放客户端。$\r$\n$\r$\n下一步可以选择安装位置。默认安装到当前用户目录，无需管理员权限；也可以点「浏览」选择其它你有写权限的文件夹。$\r$\n$\r$\n安装不会删除已有的登录会话、收藏、历史和设置。"
!define MUI_DIRECTORYPAGE_TEXT_TOP "请选择 CloudTV 的安装位置。默认是当前用户目录；可点「浏览」选其它位置。卸载时只应移除 CloudTV 自己安装的文件。"
!define MUI_FINISHPAGE_RUN "$INSTDIR\CloudTv.exe"
!define MUI_FINISHPAGE_RUN_TEXT "启动 CloudTV"
!define MUI_FINISHPAGE_LINK "项目说明（README）"
!define MUI_FINISHPAGE_LINK_LOCATION "$INSTDIR\README.md"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "CloudTV"
VIAddVersionKey "FileDescription" "CloudTV Windows 安装程序"
VIAddVersionKey "FileVersion" "${VERSION}.0"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "CloudTV contributors"
VIAddVersionKey "LegalCopyright" "GPL-3.0"

Section "CloudTV 主程序" SecCore
  SectionIn RO
  SetOutPath "$INSTDIR"
  CreateDirectory "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  WriteRegStr HKCU "${APP_REG_KEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "CloudTV"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "CloudTV contributors"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\CloudTv.exe,0"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" ${STAGE_SIZE_KB}
SectionEnd

Section "桌面快捷方式" SecDesktop
  CreateShortcut "$DESKTOP\CloudTV.lnk" "$INSTDIR\CloudTv.exe"
SectionEnd

Section "开始菜单快捷方式" SecStartMenu
  CreateDirectory "$SMPROGRAMS\CloudTV"
  CreateShortcut "$SMPROGRAMS\CloudTV\CloudTV.lnk" "$INSTDIR\CloudTv.exe"
  CreateShortcut "$SMPROGRAMS\CloudTV\卸载 CloudTV.lnk" "$INSTDIR\Uninstall.exe"
SectionEnd

Section "复制程序文件" SecFiles
  SectionIn RO
  SetOutPath "$INSTDIR"
  File /r "${STAGE}\*.*"
  File "..\..\LICENSE"
  File "..\README.md"
SectionEnd

Section "Uninstall"
  Delete "$DESKTOP\CloudTV.lnk"
  Delete "$SMPROGRAMS\CloudTV\CloudTV.lnk"
  Delete "$SMPROGRAMS\CloudTV\卸载 CloudTV.lnk"
  RMDir "$SMPROGRAMS\CloudTV"
  RMDir /r "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "${APP_REG_KEY}"
SectionEnd
