# Thermo — Handoff

**Last updated:** 2026-11-15  
**Project:** [GitHub — lupixele/Thermo](https://github.com/lupixele/Thermo)  
**Current branch:** `main`  
**Local project:** `P:\Magnanimity\Projects\Thermo`

## Purpose and current product

Thermo is a Windows PowerToys Command Palette extension with six independent Dock bands and a dashboard:

- CPU package/core temperature (`CPU Core`)
- CPU core average (`CPU Avg`)
- GPU core temperature (`GPU Core`)
- CPU utilization
- GPU utilization
- RAM used in GB on the Dock (`RAM: 14.1 GB`); percentage and used/total detail remain available on the dashboard

Uses Segoe Fluent Icons and has no emoji or chart embellishments.

## Architecture

- **Extension:** `Thermo/` — .NET 10, target `net10.0-windows10.0.26100.0`, out-of-process COM `IExtension` provider for `com.microsoft.commandpalette`. `ThermoCommandsProvider` exposes the top-level command and six `WrappedDockItem` bands with IDs `thermo.hardware.*`.
- **Sensor layer:** `Thermo/Services/TemperatureService.cs` uses LibreHardwareMonitorLib 0.9.6 for CPU/GPU sensors, Win32 `GetSystemTimes` for CPU load, and `GlobalMemoryStatusEx` for RAM. The RAM Dock formatter is `FormatMemoryDock()` and should return used GB only.
- **Elevated CPU helper:** `ThermoHelper/` samples CPU MSRs and serves readings over named pipe `ThermoCpuPipe`, with a ProgramData fallback file. The helper is intended to run elevated via the `ThermoHardwareHelper` Scheduled Task.
- **Installer:** `setup.iss` (Inno Setup) copies the extension/helper files, registers the package for the original user, sets up the helper, and restarts Command Palette. `Install-ThermoHelper.ps1` and `Uninstall-ThermoHelper.ps1` manage the task.

## Repositories and publishing

- Source: https://github.com/lupixele/Thermo
- GitHub Release: https://github.com/lupixele/Thermo/releases/tag/v1.0.0
- WinGet PR: [microsoft/winget-pkgs#454866](https://github.com/microsoft/winget-pkgs/pull/454866), package ID `lupixele.Thermo`.
- At the last verified check (2026-10-18), CLA was signed, 11 checks passed, and the PR awaited community moderator approval. **Recheck its status before assuming it merged or is published.**

## Post-reset install incident and current state

After the Windows reset, the user installed PawnIO and the v1.0.0 Thermo installer. The package registered, but initial Command Palette discovery failed. Investigation found:

1. Installer placed the package at `P:\Program Files\Thermo` (user intentionally selected a non-C path).
2. The installer’s helper setup script had a hard-coded pre-reset source-tree path and did not install the helper from the selected install directory.
3. Manual package registration succeeded, and Command Palette logs later showed `Loaded 1 command(s) and 6 band(s)` from Thermo.
4. The helper was separately started from the Scheduled Task and produced fresh CPU data in `C:\ProgramData\Thermo\sensors.json`.
5. A build output DLL was manually copied into the installed package during diagnosis. That temporarily caused launch trouble because the installed folder contained conflicting local .NET host/runtime files. Removing the app-local host files and copying the complete clean build output restored launch.
6. The RAM Dock-label update exists in source (`FormatMemoryDock()` and `ThermoCommandsProvider` use it), but the user reported that the Dock entry disappeared after manual replacement/reload. Do not claim the currently installed package is healthy until reprobed against the latest logs and binaries.

### Important unresolved release mismatch

The v1.0.0 installer currently attached to the GitHub release was built before the final RAM-only-GB change and before the post-reset installer fixes. The package is still versioned `1.0.0`, its WinGet manifest points to that release installer, and the manifest checksum must match the hosted installer. Do **not** overwrite the v1.0.0 asset with materially changed bits while the WinGet PR references its checksum. Build a new version (for example `1.0.1`), update the installer version and WinGet manifests/checksum, create a new release, then update/submit the WinGet manifest according to the PR state.

## Working tree at handoff

At the last check, `main` was tracking `origin/main`, with two local uncommitted changes:

- `Install-ThermoHelper.ps1` — modified to prefer the helper beside the installed extension, while retaining development-path fallbacks.
- `setup.iss` — modified to package `ThermoHelper.*`, wait for install actions, and restart Command Palette.

These are intentional in-progress fixes; inspect the diff before extending them. The generated `installer/` directory is local build output and is not tracked.

## Build and verification

1. Requires .NET SDK 10; after reset the SDK had to be reinstalled. Current-session build encountered NuGet DNS/transport failures while restoring targeting packs, so the latest source change has **not** been verified by a fresh complete build.
2. Build from the repository root, using the x64 platform (without passing a solution-wide RID):
   ```powershell
   dotnet build Thermo.sln -c Debug -p:Platform=x64 --nologo
   ```
3. Run `winget validate --manifest winget/manifests/l/lupixele/Thermo/1.0.0` for the current manifest set.
4. Use Inno Setup 6 compiler (`ISCC.exe setup.iss`) to build the installer after the project builds.
5. For local package registration, register the generated `Thermo/Thermo.csproj` package manifest in the output folder with `Add-AppxPackage -Register ...\AppxManifest.xml` as the intended user. Restart Command Palette or use its extension reload command.
6. Check `C:\Users\<user>\AppData\Local\Microsoft\PowerToys\CmdPal\Logs\<version>\Log_*.log` for `Started extension ThermoExtension` and `Loaded 1 command(s) and 6 band(s)`.
7. Verify actual Dock edit entries and the RAM text in the running app; successful package registration alone is not sufficient.

## Next actions

1. Recheck Appx registration, installed files, Scheduled Task action, helper process/data freshness, and current CmdPal logs on the reset machine.
2. Fix installer helper paths to be relative to `{app}` and ensure the helper files are copied beside `Thermo.exe`; test install, uninstall, and reinstall using a non-C default path.
3. Obtain a clean build after NuGet connectivity is available; test the new installer from a clean/uninstalled state, not by manually copying DLLs.
4. Release the installer/source fix as a new version and update its WinGet manifest URL and SHA256; check the existing WinGet PR before changing its branch.
5. Commit the two intentional working-tree changes only after they pass clean-install verification; then update this handoff and `PROGRESS.md`.

## Backups

- Project source/history are in the standalone Git repository at `P:\Magnanimity\Projects\Thermo\.git` and on GitHub.
- A pre-reset system backup also exists at `P:\SystemBackup_BeforeReset`, but the Thermo project’s authoritative copy is its repository and release artifacts, not that broad backup.
