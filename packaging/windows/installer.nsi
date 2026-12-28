; Lo compila `cargo xtask package`. Instala solo para la persona que lo ejecuta,
; sin permisos de administrador.
Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel user
ManifestDPIAware true

!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh
; Lo genera xtask: la macro DeleteInstalled borra, uno a uno, los archivos de
; esta versión. Así nunca se borra nada que no pusiera el instalador.
!include "${FILES}"

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tramoya"

Name "Tramoya"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\Tramoya"
InstallDirRegKey HKCU "Software\Tramoya" "InstallDir"
BrandingText "Tramoya ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey /LANG=1034 ProductName "Tramoya"
VIAddVersionKey /LANG=1034 FileDescription "Instalador de Tramoya"
VIAddVersionKey /LANG=1034 FileVersion "${VERSION}"
VIAddVersionKey /LANG=1034 ProductVersion "${VERSION}"
VIAddVersionKey /LANG=1034 LegalCopyright "GPL-3.0-or-later"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_FINISHPAGE_RUN "$INSTDIR\bin\64bit\tramoya.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Abrir Tramoya"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

; Sale si el ejecutable está en uso.
!macro CheckClosed EXE
  ${If} ${FileExists} "$INSTDIR\bin\64bit\${EXE}"
    ClearErrors
    FileOpen $0 "$INSTDIR\bin\64bit\${EXE}" a
    ${If} ${Errors}
      MessageBox MB_OK|MB_ICONEXCLAMATION "Tramoya está en uso. Ciérrala, cierra también el asistente que tengas conectado (Claude Desktop, por ejemplo) y vuelve a intentarlo." /SD IDOK
      SetErrorLevel 3
      Quit
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "Tramoya necesita Windows de 64 bits." /SD IDOK
    SetErrorLevel 2
    Quit
  ${EndIf}
  ; El motor está compilado con Visual C++ 14.44 y necesita su biblioteca.
  SetRegView 64
  ReadRegDWORD $0 HKLM "SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64" "Installed"
  ReadRegDWORD $1 HKLM "SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64" "Minor"
  ${If} $0 != 1
  ${OrIf} $1 < 44
    MessageBox MB_YESNO|MB_ICONEXCLAMATION "Falta Microsoft Visual C++ Redistributable (x64) o es antiguo, y Tramoya lo necesita.$\r$\n$\r$\n¿Abrir la descarga oficial de Microsoft? Instálalo y vuelve a abrir este instalador." /SD IDNO IDNO skip_download
    ExecShell "open" "https://aka.ms/vs/17/release/vc_redist.x64.exe"
    skip_download:
    SetErrorLevel 4
    Quit
  ${EndIf}
FunctionEnd

Section
  !insertmacro CheckClosed "tramoya.exe"
  !insertmacro CheckClosed "tramoya-mcp.exe"
  ; Al actualizar, la versión anterior retira primero sus propios archivos.
  ${If} ${FileExists} "$INSTDIR\Desinstalar.exe"
    ExecWait '"$INSTDIR\Desinstalar.exe" /S _?=$INSTDIR'
  ${EndIf}

  SetOutPath "$INSTDIR"
  ClearErrors
  File /r "${APP}\*.*"
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "No se pudieron copiar todos los archivos a $INSTDIR." /SD IDOK
    SetErrorLevel 5
    Quit
  ${EndIf}
  WriteUninstaller "$INSTDIR\Desinstalar.exe"
  CreateShortcut "$SMPROGRAMS\Tramoya.lnk" "$INSTDIR\bin\64bit\tramoya.exe"

  WriteRegStr HKCU "Software\Tramoya" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Tramoya"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\bin\64bit\tramoya.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Desinstalar.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\Desinstalar.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
SectionEnd

Function un.onInit
  SetRegView 64
  !insertmacro CheckClosed "tramoya.exe"
  !insertmacro CheckClosed "tramoya-mcp.exe"
FunctionEnd

; Los proyectos, los ajustes y las claves guardadas no se tocan.
Section Uninstall
  !insertmacro DeleteInstalled
  Delete "$INSTDIR\Desinstalar.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Tramoya.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  DeleteRegKey HKCU "Software\Tramoya"
SectionEnd
