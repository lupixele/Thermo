# Stop and remove Thermo processes and the ThermoHardwareHelper scheduled task
$ErrorActionPreference = 'SilentlyContinue'

Stop-Process -Name "Thermo" -Force
Stop-Process -Name "ThermoHelper" -Force
Unregister-ScheduledTask -TaskName "ThermoHardwareHelper" -Confirm:$false

Write-Host "Thermo processes and ThermoHardwareHelper task removed." -ForegroundColor Green
