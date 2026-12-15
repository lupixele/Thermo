; Inno Setup script for Thermo (Rust) — Ultra-Lightweight Native Hardware Dock
#define MyAppName "Thermo (Rust)"
#define MyAppVersion "1.0.0"
#define MyAppPublisher "lupixele"
#define MyAppURL "https://github.com/lupixele/Thermo"

[Setup]
AppId={{8E5F2A7B-4A91-4E2B-B4E5-391C2A80C5F1}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
DefaultDirName={autopf}\ThermoRust
DefaultGroupName={#MyAppName}
OutputDir=installer
OutputBaseFilename=Thermo-Rust-Setup-{#MyAppVersion}-x64
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "Start Thermo (Rust) automatically at Windows logon"; Flags: checkedonce
Name: "helper"; Description: "Enable elevated CPU temp & Lenovo fan sensor helper (recommended)"; Flags: checkedonce

[Files]
Source: "ThermoRust\target\release\thermo-rust.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Thermo (Rust)"; Filename: "{app}\thermo-rust.exe"
Name: "{userstartup}\Thermo (Rust)"; Filename: "{app}\thermo-rust.exe"; Tasks: autostart

[Run]
Filename: "powershell.exe"; \
  Parameters: "-NoProfile -ExecutionPolicy Bypass -Command ""$a = New-ScheduledTaskAction -Execute '{app}\thermo-rust.exe' -Argument '--helper'; $t = New-ScheduledTaskTrigger -AtLogOn; $p = New-ScheduledTaskPrincipal -UserId $env:USERNAME -RunLevel Highest; $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero); Register-ScheduledTask -TaskName 'ThermoHardwareHelper' -Action $a -Trigger $t -Principal $p -Settings $s -Force | Out-Null; Start-ScheduledTask -TaskName 'ThermoHardwareHelper' -EA SilentlyContinue"""; \
  Tasks: helper; Flags: runhidden waituntilterminated

Filename: "{app}\thermo-rust.exe"; \
  Description: "Launch Thermo (Rust)"; \
  Flags: nowait postinstall runasoriginaluser skipifsilent

[UninstallRun]
Filename: "powershell.exe"; \
  Parameters: "-NoProfile -ExecutionPolicy Bypass -Command ""Stop-ScheduledTask -TaskName 'ThermoHardwareHelper' -EA SilentlyContinue; Unregister-ScheduledTask -TaskName 'ThermoHardwareHelper' -Confirm:$false -EA SilentlyContinue; Stop-Process -Name 'thermo-rust' -Force -EA SilentlyContinue"""; \
  RunOnceId: "RemoveThermoRustHelper"; Flags: runhidden waituntilterminated

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Exec('powershell.exe', '-NoProfile -ExecutionPolicy Bypass -Command "Stop-ScheduledTask -TaskName ''ThermoHardwareHelper'' -EA SilentlyContinue; Stop-Process -Name ''thermo-rust'' -Force -EA SilentlyContinue"', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := '';
end;
