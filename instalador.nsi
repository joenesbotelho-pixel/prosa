; Instalador do Prosa: só para o usuário atual, sem pedir administrador.
Unicode true
!include MUI2.nsh
!include FileFunc.nsh
!include WinVer.nsh
!include x64.nsh
!define CHAVE "Software\Microsoft\Windows\CurrentVersion\Uninstall\Prosa"

Name "Prosa"
OutFile "${SAIDA}"
InstallDir "$LOCALAPPDATA\Programs\Prosa"
InstallDirRegKey HKCU "${CHAVE}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Prosa ${VERSAO}"
VIProductVersion "${VERSAO}.0"
VIAddVersionKey "ProductName" "Prosa"
VIAddVersionKey "FileDescription" "Instalador do Prosa"
VIAddVersionKey "FileVersion" "${VERSAO}"
VIAddVersionKey "LegalCopyright" "GPL-3.0"

!define MUI_ICON "app\assets\prosa.ico"
!define MUI_UNICON "app\assets\prosa.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\Prosa.exe"
!define MUI_COMPONENTSPAGE_NODESC
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "PortugueseBR"

; O Windows não deixa abrir para escrita um programa em uso.
!macro FECHADO
  ${Do}
    ${IfNot} ${FileExists} "$INSTDIR\Prosa.exe"
      ${ExitDo}
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\Prosa.exe" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "O Prosa está aberto. Feche-o e tente de novo." /SD IDCANCEL IDRETRY +3
    SetErrorLevel 2
    Quit
  ${Loop}
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "O Prosa precisa do Windows 10 ou 11 de 64 bits." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "Prosa" principal
  SectionIn RO
  !insertmacro FECHADO
  RMDir /r "$INSTDIR\obs"
  SetOutPath "$INSTDIR"
  File /r "dist\Prosa\*"
  WriteUninstaller "$INSTDIR\Desinstalar.exe"
  CreateShortcut "$SMPROGRAMS\Prosa.lnk" "$INSTDIR\Prosa.exe"
  WriteRegStr HKCU "${CHAVE}" "DisplayName" "Prosa"
  WriteRegStr HKCU "${CHAVE}" "DisplayVersion" "${VERSAO}"
  WriteRegStr HKCU "${CHAVE}" "Publisher" "Prosa"
  WriteRegStr HKCU "${CHAVE}" "DisplayIcon" "$INSTDIR\Prosa.exe"
  WriteRegStr HKCU "${CHAVE}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${CHAVE}" "UninstallString" '"$INSTDIR\Desinstalar.exe"'
  WriteRegStr HKCU "${CHAVE}" "QuietUninstallString" '"$INSTDIR\Desinstalar.exe" /S'
  WriteRegDWORD HKCU "${CHAVE}" "NoModify" 1
  WriteRegDWORD HKCU "${CHAVE}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${CHAVE}" "EstimatedSize" $0
SectionEnd

Section "Atalho na área de trabalho"
  CreateShortcut "$DESKTOP\Prosa.lnk" "$INSTDIR\Prosa.exe"
SectionEnd

Section "Uninstall"
  !insertmacro FECHADO
  ; Contas e mensagens ficam em %APPDATA%\Prosa, salvo se a pessoa pedir.
  MessageBox MB_YESNO|MB_DEFBUTTON2|MB_ICONQUESTION "Apagar também suas contas, ajustes e mensagens deste computador? Não dá para desfazer." /SD IDNO IDNO +2
    RMDir /r "$APPDATA\Prosa"
  RMDir /r "$INSTDIR\obs"
  RMDir /r "$INSTDIR\licencas"
  Delete "$INSTDIR\Prosa.exe"
  Delete "$INSTDIR\prosa-decoder.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Desinstalar.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Prosa.lnk"
  Delete "$DESKTOP\Prosa.lnk"
  System::Call 'userenv::DeleteAppContainerProfile(w "Prosa.Decoder")'
  DeleteRegKey HKCU "${CHAVE}"
SectionEnd
