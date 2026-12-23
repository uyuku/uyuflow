; Installs for the current user; no administrator rights needed. Built by build.ps1.
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\uyuflow"

Name "uyuflow ${VERSION}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\uyuflow"
InstallDirRegKey HKCU "Software\uyuflow" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true

!define MUI_ICON "..\..\assets\uyuflow.ico"
!define MUI_UNICON "..\..\assets\uyuflow.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\uyuflow.exe"
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Turkish"

Section "uyuflow" Main
    SectionIn RO
    SetOutPath "$INSTDIR"
    File /r "${STAGE}\*"
    CreateShortcut "$SMPROGRAMS\uyuflow.lnk" "$INSTDIR\uyuflow.exe"
    WriteRegStr HKCU "Software\uyuflow" "InstallDir" "$INSTDIR"
    WriteUninstaller "$INSTDIR\uninstall.exe"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "uyuflow"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" "$INSTDIR\uyuflow.exe"
    WriteRegStr HKCU "${UNINSTALL}" "Publisher" "Necdet Omer BARUT"
    WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
    ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
    WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0
SectionEnd

; Adds uyuflow to "Open with"; the program that opens these files by default stays as it is.
Section "Offer uyuflow for .inp and .net files" OpenWith
    WriteRegStr HKCU "Software\Classes\uyuflow.project" "" "EPANET or SWMM project"
    WriteRegStr HKCU "Software\Classes\uyuflow.project\DefaultIcon" "" "$INSTDIR\uyuflow.exe,0"
    WriteRegStr HKCU "Software\Classes\uyuflow.project\shell\open\command" "" '"$INSTDIR\uyuflow.exe" "%1"'
    WriteRegStr HKCU "Software\Classes\.inp\OpenWithProgids" "uyuflow.project" ""
    WriteRegStr HKCU "Software\Classes\.net\OpenWithProgids" "uyuflow.project" ""
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section /o "Desktop shortcut" Desktop
    CreateShortcut "$DESKTOP\uyuflow.lnk" "$INSTDIR\uyuflow.exe"
SectionEnd

; Settings and recovery copies in %APPDATA%\uyuflow are kept.
Section "Uninstall"
    Delete "$SMPROGRAMS\uyuflow.lnk"
    Delete "$DESKTOP\uyuflow.lnk"
    Delete "$INSTDIR\uyuflow.exe"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\NOTICE.md"
    Delete "$INSTDIR\README.md"
    Delete "$INSTDIR\CHANGELOG.md"
    Delete "$INSTDIR\docs\audit\*.md"
    RMDir "$INSTDIR\docs\audit"
    Delete "$INSTDIR\docs\*.md"
    RMDir "$INSTDIR\docs"
    Delete "$INSTDIR\licenses\*.txt"
    RMDir "$INSTDIR\licenses"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"
    DeleteRegValue HKCU "Software\Classes\.inp\OpenWithProgids" "uyuflow.project"
    DeleteRegValue HKCU "Software\Classes\.net\OpenWithProgids" "uyuflow.project"
    DeleteRegKey HKCU "Software\Classes\uyuflow.project"
    DeleteRegKey HKCU "Software\uyuflow"
    DeleteRegKey HKCU "${UNINSTALL}"
SectionEnd
