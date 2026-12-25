; Installer for the current user, without administrator rights. Built by scripts/package.ps1:
;   ISCC /DVersion=0.1.0-alpha.1 /DSource=<folder with the files> /O<output folder> medalcraft.iss
; /DTest makes a copy that shares nothing with the real one: another identity, name and
; folder, no shortcut.
#ifndef Version
  #error Version is missing
#endif
#ifndef Source
  #error Source is missing
#endif
#ifdef Test
  #define Id "{{0C7C6D0A-7C1E-4B52-9B0B-6E8D3B1F5A11}"
  #define Name "MedalCraft próba"
  #define OutName "MedalCraft-test"
#else
  ; Never change it: a new one would install next to the old version instead of over it.
  #define Id "{{6F0E3C52-4F5B-4D2C-9E0E-2A9B7C1D8E43}"
  #define Name "MedalCraft"
  #define OutName "MedalCraft"
#endif
#define Exe "medalcraft-desktop.exe"
#define Url "https://github.com/AvelDev/MedalCraft"

[Setup]
AppId={#Id}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=AvelDev
AppPublisherURL={#Url}
AppSupportURL={#Url}/issues
AppUpdatesURL={#Url}/releases
; Windows takes only numbers here, so 0.1.0-alpha.1 is 0.1.0 to it. Nothing compares them:
; an update replaces every file, whatever its version.
VersionInfoVersion={#Copy(Version, 1, Pos("-", Version + "-") - 1)}
VersionInfoTextVersion={#Version}
VersionInfoProductTextVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 2004: the first one with everything the capture needs.
MinVersion=10.0.19041
; The application ends itself, see PrepareToInstall; Windows would cut off a clip being saved.
CloseApplications=no
SetupIconFile=..\assets\icon\medalcraft.ico
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName={#Name}
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
OutputBaseFilename={#OutName}-{#Version}-setup

[Languages]
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[InstallDelete]
; Notices of parts that a new version no longer has.
Type: filesandordirs; Name: "{app}\licenses"

#ifndef Test
[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Exe}"
#endif

[Run]
Filename: "{app}\{#Exe}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent
; A silent update starts again what it ended.
Filename: "{app}\{#Exe}"; Parameters: "--background"; Flags: nowait; Check: EndedSilently

[Code]
const
  NothingRan = 0;
  Ended = 10;

var
  WasRunning: Boolean;

function Run(Arguments: String): Integer;
begin
  if not Exec(ExpandConstant('{app}\{#Exe}'), Arguments, '', SW_HIDE, ewWaitUntilTerminated, Result) then
    Result := -1;
end;

{ False when the application still runs. It is never killed: it may be writing a file. }
function EndApplication: Boolean;
var
  Code: Integer;
begin
  Result := True;
  if FileExists(ExpandConstant('{app}\{#Exe}')) then
  begin
    Code := Run('--quit');
    Log(Format('--quit: %d', [Code]));
    WasRunning := WasRunning or (Code = Ended);
    Result := (Code = NothingRan) or (Code = Ended);
  end;
end;

function EndedSilently: Boolean;
begin
  Result := WasRunning and WizardSilent;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo,
  MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
begin
  Result := MemoDirInfo;
  if FileExists(ExpandConstant('{app}\{#Exe}')) then
  begin
    if Result <> '' then
      Result := Result + NewLine + NewLine;
    Result := Result +
      'Jeśli MedalCraft działa, instalator go zamknie. Trwające nagranie zostanie zapisane.' + NewLine +
      'Ustawienia i klipy zostaną bez zmian.';
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  WizardForm.PreparingLabel.Caption := 'Zamykanie MedalCraft. Zapis nagrania może chwilę potrwać.';
  WizardForm.PreparingLabel.Visible := True;
  if not EndApplication then
    Result := 'MedalCraft nadal działa. Zamknij go: prawy przycisk na ikonie obok zegara, „Zakończ”. Potem spróbuj ponownie.';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  if not EndApplication then
  begin
    SuppressibleMsgBox('MedalCraft nadal działa, więc nic nie usunięto. Zamknij go i spróbuj ponownie.',
      mbError, MB_OK, IDOK);
    Abort;
  end;
  Run('--remove-autostart');
  if SuppressibleMsgBox('Usunąć też ustawienia i logi?' + #13#10#13#10 +
    'Klipy, nagrania i zrzuty ekranu zostaną na dysku w każdym przypadku.',
    mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
    if Run('--remove-data') <> 0 then
      SuppressibleMsgBox('Części ustawień nie udało się usunąć. Są w folderze %APPDATA%\MedalCraft.',
        mbError, MB_OK, IDOK);
end;
