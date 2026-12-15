# Register Thermo (--helper) as an elevated background scheduled task
# Runs automatically at logon with highest privileges so CPU MSR temperatures
# can be sampled with zero UAC prompts.

$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Host "Elevating to Administrator to register scheduled task..." -ForegroundColor Yellow
    Start-Process powershell.exe -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`"" -Verb RunAs -Wait
    exit
}

$thermoExe = Join-Path $PSScriptRoot "Thermo.exe"
if (-not (Test-Path $thermoExe)) {
    $thermoExe = Join-Path $PSScriptRoot "ThermoDock\bin\x64\Release\net10.0-windows10.0.26100.0\win-x64\Thermo.exe"
}
if (-not (Test-Path $thermoExe)) {
    $thermoExe = Join-Path $PSScriptRoot "ThermoDock\bin\x64\Debug\net10.0-windows10.0.26100.0\win-x64\Thermo.exe"
}

if (-not (Test-Path $thermoExe)) {
    Write-Error "Thermo.exe not found at $thermoExe. Build ThermoDock first."
    exit 1
}

Write-Host "Registering ThermoHardwareHelper scheduled task..." -ForegroundColor Cyan

$action = New-ScheduledTaskAction -Execute $thermoExe -Argument "--helper"
$trigger = New-ScheduledTaskTrigger -AtLogOn
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero)

Register-ScheduledTask -TaskName "ThermoHardwareHelper" -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName "ThermoHardwareHelper" -ErrorAction SilentlyContinue

Write-Host "ThermoHardwareHelper successfully registered and started!" -ForegroundColor Green
