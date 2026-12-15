; Inno Setup script for Thermo — Standalone Lightweight Hardware Dock
#define MyAppName "Thermo"
#define MyAppVersion "2.0.5"
#define MyAppPublisher "lupixele"
#define MyAppURL "https://github.com/lupixele/Thermo"

[Setup]
AppId={{0E8AB9C8-B702-4684-AFF0-80165DD8260A}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
OutputDir=installer
OutputBaseFilename={#MyAppName}-Setup-{#MyAppVersion}-x64
Compression=lzma
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "Start Thermo Dock automatically at Windows logon"; Flags: checkedonce

[Files]
Source: "ThermoDock\bin\x64\Release\net10.0-windows10.0.26100.0\win-x64\*"; DestDir: "{app}"; Excludes: "*.pdb"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "Install-ThermoHelper.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "Uninstall-ThermoHelper.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Thermo"; Filename: "{app}\Thermo.exe"
Name: "{userstartup}\Thermo"; Filename: "{app}\Thermo.exe"; Tasks: autostart

[InstallDelete]
Type: filesandordirs; Name: "{app}\publish"
Type: filesandordirs; Name: "{app}\Assets"
Type: files; Name: "{app}\AppxManifest.xml"
Type: files; Name: "{app}\ThermoHelper.*"
Type: files; Name: "{app}\*.build.appxrecipe"

[Run]
; 1. Remove legacy Command Palette Appx extension if present
Filename: "powershell.exe"; \
  Parameters: "-NoProfile -ExecutionPolicy Bypass -Command ""Get-AppxPackage *ThermoExtension* | Remove-AppxPackage -EA SilentlyContinue"""; \
  Flags: runhidden runasoriginaluser waituntilterminated

; 2. Register elevated background task helper (Thermo.exe --helper)
Filename: "powershell.exe"; \
  Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\Install-ThermoHelper.ps1"""; \
  Flags: runhidden waituntilterminated

; 3. Launch standalone Thermo Dock
Filename: "{app}\Thermo.exe"; \
  Flags: nowait runasoriginaluser

[UninstallRun]
Filename: "powershell.exe"; \
  Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\Uninstall-ThermoHelper.ps1"""; \
  RunOnceId: "RemoveThermoHelper"; Flags: runhidden waituntilterminated

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Exec('powershell.exe', '-NoProfile -ExecutionPolicy Bypass -Command "Stop-ScheduledTask -TaskName ''ThermoHardwareHelper'' -EA SilentlyContinue; Stop-Process -Name ''Thermo'',''ThermoHelper'' -Force -EA SilentlyContinue"', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := '';
end;
