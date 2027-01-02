; Builds the installer:  iscc /DVersion=2.0.1 /DSource=C:\package rust\windows\seerr.iss
; Source holds seerr.exe and version.txt.
#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Source
  #define Source "..\target\release"
#endif

[Setup]
; The same id as the earlier installer, so it updates that one in place
AppId={{6E0D2C0B-6C43-4D0D-9B53-7B2A5E1F9A55}
AppName=Seerr with Audiobooks
AppVersion={#Version}
AppPublisher=BestYohman
AppPublisherURL=https://github.com/BestYohman/seerr
DefaultDirName={autopf}\Seerr
DefaultGroupName=Seerr
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=admin
OutputBaseFilename=Seerr-Setup
SetupIconFile=..\..\public\favicon.ico
UninstallDisplayIcon={app}\seerr.exe
Compression=lzma2/normal
SolidCompression=yes
WizardStyle=modern
CloseApplications=no

[Tasks]
Name: firewall; Description: "Let other devices on the network open Seerr"

[InstallDelete]
; What the earlier installer put here: Node.js, the app and the service program.
; The settings are not in here.
Type: filesandordirs; Name: "{app}\app"
Type: filesandordirs; Name: "{app}\node"
Type: filesandordirs; Name: "{app}\service"

[Files]
Source: "{#Source}\seerr.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\version.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "update.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "wait.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\public\favicon.ico"; DestDir: "{app}"; DestName: "seerr.ico"; Flags: ignoreversion

[Icons]
Name: "{group}\Open Seerr"; Filename: "http://localhost:5055"; IconFilename: "{app}\seerr.ico"
Name: "{group}\Update Seerr"; Filename: "{sysnative}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File ""{app}\update.ps1"""; IconFilename: "{app}\seerr.ico"

[Run]
Filename: "http://localhost:5055"; Description: "Open Seerr"; Flags: postinstall shellexec nowait skipifsilent

[Code]
function RunHidden(const FileName, Parameters: String): Integer;
begin
  if not Exec(FileName, Parameters, '', SW_HIDE, ewWaitUntilTerminated, Result) then
    Result := -1;
  Log(FileName + ' ' + Parameters + ' -> ' + IntToStr(Result));
end;

function PowerShell(const Parameters: String): Integer;
begin
  Result := RunHidden(
    ExpandConstant('{sysnative}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -ExecutionPolicy Bypass ' + Parameters);
end;

{ Stops and removes the service: the earlier installer's (run by its own
  service program) or this one's (seerr.exe itself) }
procedure RemoveService(const Folder: String);
var
  Old: String;
begin
  Old := Folder + '\service\seerr-service.exe';
  if FileExists(Old) then
  begin
    RunHidden(Old, 'stopwait');
    RunHidden(Old, 'uninstall');
  end;
  PowerShell('-Command "$s = Get-Service Seerr -ErrorAction SilentlyContinue; if ($s) { if ($s.Status -ne ''Stopped'') { Stop-Service Seerr -Force; $s.WaitForStatus(''Stopped'', ''00:00:30'') }; sc.exe delete Seerr | Out-Null; for ($i = 0; $i -lt 30 -and (Get-Service Seerr -ErrorAction SilentlyContinue); $i++) { Start-Sleep 1 } }"');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  RemoveService(ExpandConstant('{app}'));

  if PowerShell('-Command "if (Get-NetTCPConnection -LocalPort 5055 -State Listen -ErrorAction SilentlyContinue) { exit 9 }"') = 9 then
    Result := 'Another program is already using port 5055. If that is the Docker version of Seerr, stop it first and then run this again.';
end;

procedure SetUpService;
var
  App, Data, Exe: String;
begin
  App := ExpandConstant('{app}');
  Data := ExpandConstant('{commonappdata}\Seerr');
  Exe := App + '\seerr.exe';

  WizardForm.StatusLabel.Caption := 'Setting up the service...';
  { The settings hold API keys: only administrators and the service get in. }
  ForceDirectories(Data + '\logs');
  if RunHidden(ExpandConstant('{sys}\icacls.exe'),
    '"' + Data + '" /inheritance:r /grant:r *S-1-5-32-544:(OI)(CI)F *S-1-5-18:(OI)(CI)F *S-1-5-19:(OI)(CI)M') <> 0 then
    RaiseException('The folder for the settings could not be prepared.');

  { An account with few rights instead of the system's own; restarted when it stops }
  if RunHidden(ExpandConstant('{sys}\sc.exe'),
    'create Seerr binPath= "\"' + Exe + '\" service" start= auto DisplayName= "Seerr" obj= "NT AUTHORITY\LocalService" password= ""') <> 0 then
    RaiseException('The service could not be added.');
  RunHidden(ExpandConstant('{sys}\sc.exe'), 'description Seerr "Requests for movies, series and audiobooks. Open it at http://localhost:5055"');
  RunHidden(ExpandConstant('{sys}\sc.exe'), 'failure Seerr reset= 3600 actions= restart/10000/restart/10000/restart/10000');

  RunHidden(ExpandConstant('{sys}\netsh.exe'), 'advfirewall firewall delete rule name="Seerr"');
  if WizardIsTaskSelected('firewall') then
    RunHidden(ExpandConstant('{sys}\netsh.exe'), 'advfirewall firewall add rule name="Seerr" dir=in action=allow protocol=TCP localport=5055 program="' + Exe + '"');

  WizardForm.StatusLabel.Caption := 'Starting Seerr...';
  RunHidden(ExpandConstant('{sys}\sc.exe'), 'start Seerr');
  if PowerShell('-File "' + App + '\wait.ps1"') <> 0 then
    SuppressibleMsgBox('Seerr is installed, but did not start yet. If it does not open in a few minutes, the reason is in ' + Data + '\logs.', mbError, MB_OK, IDOK);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SetUpService;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    RemoveService(ExpandConstant('{app}'));
    RunHidden(ExpandConstant('{sys}\netsh.exe'), 'advfirewall firewall delete rule name="Seerr"');
  end;
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent then
    MsgBox('Your settings and requests are still in ' + ExpandConstant('{commonappdata}\Seerr') + '. Delete that folder if you do not need them.', mbInformation, MB_OK);
end;
