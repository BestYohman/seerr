; Builds the installer:  iscc /DVersion=1.0.5 /DSource=C:\package windows\seerr.iss
#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Source
  #define Source "..\package"
#endif

[Setup]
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
SetupIconFile=..\public\favicon.ico
UninstallDisplayIcon={app}\seerr.ico
Compression=lzma2/normal
SolidCompression=yes
WizardStyle=modern
CloseApplications=no

[Tasks]
Name: firewall; Description: "Let other devices on the network open Seerr"

[InstallDelete]
; Files of the previous version have other names. The settings are not in here.
Type: filesandordirs; Name: "{app}\app"
Type: filesandordirs; Name: "{app}\node"

[Files]
Source: "{#Source}\app\*"; DestDir: "{app}\app"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "{#Source}\node\*"; DestDir: "{app}\node"; Flags: ignoreversion
Source: "{#Source}\seerr-service.exe"; DestDir: "{app}\service"; Flags: ignoreversion
Source: "seerr-service.xml"; DestDir: "{app}\service"; Flags: ignoreversion
Source: "update.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "wait.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\version.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\public\favicon.ico"; DestDir: "{app}"; DestName: "seerr.ico"; Flags: ignoreversion

[Icons]
Name: "{group}\Open Seerr"; Filename: "http://localhost:5055"; IconFilename: "{app}\seerr.ico"
Name: "{group}\Update Seerr"; Filename: "{sysnative}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File ""{app}\update.ps1"""; IconFilename: "{app}\seerr.ico"

[Run]
Filename: "http://localhost:5055"; Description: "Open Seerr"; Flags: postinstall shellexec nowait skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}\app"
Type: filesandordirs; Name: "{app}\service"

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

procedure RemoveService(const Folder: String);
var
  Service: String;
begin
  Service := Folder + '\service\seerr-service.exe';
  if FileExists(Service) then
  begin
    RunHidden(Service, 'stopwait');
    RunHidden(Service, 'uninstall');
  end;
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
  App, Data, Service: String;
begin
  App := ExpandConstant('{app}');
  Data := ExpandConstant('{commonappdata}\Seerr');
  Service := App + '\service\seerr-service.exe';

  WizardForm.StatusLabel.Caption := 'Setting up the service...';
  if RunHidden(App + '\node\node.exe', '"' + App + '\app\link.cjs"') <> 0 then
    RaiseException('The program files could not be prepared.');

  { The settings hold API keys: only administrators and the service get in. }
  ForceDirectories(Data + '\logs');
  if RunHidden(ExpandConstant('{sys}\icacls.exe'),
    '"' + Data + '" /inheritance:r /grant:r *S-1-5-32-544:(OI)(CI)F *S-1-5-18:(OI)(CI)F *S-1-5-19:(OI)(CI)M') <> 0 then
    RaiseException('The folder for the settings could not be prepared.');

  if RunHidden(Service, 'install') <> 0 then
    RaiseException('The service could not be added.');
  { An account with few rights instead of the system's own }
  if RunHidden(ExpandConstant('{sys}\sc.exe'), 'config Seerr obj= "NT AUTHORITY\LocalService" password= ""') <> 0 then
    RaiseException('The service could not be given its account.');

  RunHidden(ExpandConstant('{sys}\netsh.exe'), 'advfirewall firewall delete rule name="Seerr"');
  if WizardIsTaskSelected('firewall') then
    RunHidden(ExpandConstant('{sys}\netsh.exe'), 'advfirewall firewall add rule name="Seerr" dir=in action=allow protocol=TCP localport=5055 program="' + App + '\node\node.exe"');

  WizardForm.StatusLabel.Caption := 'Starting Seerr. This can take a few minutes...';
  RunHidden(Service, 'start');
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
