#requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$Output,
    [string]$Data = (Join-Path $PSScriptRoot '..\assets\packs\myth-survivors.mpq'),
    [ValidateSet('elwynn', 'sm', 'brm')][string]$Region = 'elwynn',
    [ValidateSet('mage', 'warrior', 'hunter')][string]$Class = 'mage',
    [ValidatePattern('^\d+x\d+$')][string]$Size = '1440x900',
    [ValidateRange(5, 120)][int]$Seconds = 32,
    [switch]$Vsync,
    [switch]$Audio
)
$ErrorActionPreference = 'Stop'
$taskExe = (Resolve-Path -LiteralPath $Exe).Path
$taskData = (Resolve-Path -LiteralPath $Data).Path
$taskOutput = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $taskOutput) { throw "Refusing existing measurement output: $taskOutput" }
$taskProfile = Join-Path $taskOutput 'profile'
$taskSmoke = Join-Path $taskOutput 'smoke'
$taskReportPath = Join-Path $taskOutput 'runtime-perf.json'
[IO.Directory]::CreateDirectory($taskProfile) | Out-Null
$taskSettings = @{
    format = 'myth-survivors-client-settings'; version = 1; locale = 'zh-CN'
    audio = @{ master = 1; music = 1; sfx = 1; ambience = 1; ui = 1 }
    video = @{ vsync = [bool]$Vsync; fullscreen = $false; bloom = $true; fxaa = $false }
    camera = @{ mouse_sensitivity = 1; invert_y = $false; auto_follow = $true }
    bindings = @{
        move_forward = 'KeyW'; move_backward = 'KeyS'; turn_left = 'KeyA'; turn_right = 'KeyD'
        strafe_left = 'KeyQ'; strafe_right = 'KeyE'; jump = 'Space'; toggle_walk = 'NumpadDivide'
        next_target = 'Tab'; character = 'KeyC'; talents = 'KeyN'; reset_camera = 'Home'
    }
    show_helmet = $true
}
$taskUtf8 = [Text.UTF8Encoding]::new($false)
if (-not ('NativePerfObservation.WindowReader' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
namespace NativePerfObservation {
    public sealed class OwnWindow {
        public long Handle; public bool Visible; public bool Minimized;
        public bool ClientRectAvailable; public int ClientWidth; public int ClientHeight;
    }
    public sealed class Observation {
        public uint ForegroundPid; public OwnWindow[] Windows;
    }
    public static class WindowReader {
        [StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
        private delegate bool EnumProc(IntPtr window, IntPtr data);
        [DllImport("user32.dll")] private static extern bool EnumWindows(EnumProc callback, IntPtr data);
        [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
        [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr window);
        [DllImport("user32.dll")] private static extern bool IsIconic(IntPtr window);
        [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr window, out Rect rect);
        public static Observation Sample(int ownPid) {
            uint foregroundPid;
            GetWindowThreadProcessId(GetForegroundWindow(), out foregroundPid);
            var windows = new List<OwnWindow>();
            EnumWindows((window, data) => {
                uint process; GetWindowThreadProcessId(window, out process);
                if (process == (uint)ownPid) {
                    Rect rect; bool available = GetClientRect(window, out rect);
                    windows.Add(new OwnWindow { Handle=window.ToInt64(), Visible=IsWindowVisible(window),
                        Minimized=IsIconic(window), ClientRectAvailable=available,
                        ClientWidth=available ? rect.Right-rect.Left : 0,
                        ClientHeight=available ? rect.Bottom-rect.Top : 0 });
                }
                return true;
            }, IntPtr.Zero);
            return new Observation { ForegroundPid=foregroundPid, Windows=windows.ToArray() };
        }
    }
}
'@
}
[IO.File]::WriteAllText((Join-Path $taskProfile 'client-settings.json'),
    ($taskSettings | ConvertTo-Json -Depth 6), $taskUtf8)
$taskArguments = @('--data', $taskData, '--class', $Class, '--region', $Region,
    '--seed', '42', '--size', $Size, '--audio', ([bool]$Audio).ToString().ToLowerInvariant(),
    '--profile-dir', $taskProfile, '--smoke-dir', $taskSmoke, '--smoke-speed', '1')
$taskStart = [Diagnostics.ProcessStartInfo]::new($taskExe)
$taskStart.UseShellExecute = $false
$taskStart.CreateNoWindow = $true
$taskStart.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
$taskStart.WorkingDirectory = Split-Path -Parent $PSScriptRoot
$taskStart.Environment['MYTH_SURVIVORS_PERF_OUT'] = $taskReportPath
$taskStart.Environment['MYTH_SURVIVORS_PERF_SECONDS'] = "$Seconds"
foreach ($taskArgument in $taskArguments) { $taskStart.ArgumentList.Add($taskArgument) }
$taskStart.RedirectStandardOutput = $true
$taskStart.RedirectStandardError = $true
$taskStarted = [DateTimeOffset]::UtcNow
$taskWatch = [Diagnostics.Stopwatch]::StartNew()
$taskProcess = [Diagnostics.Process]::Start($taskStart)
$taskStdout = $taskProcess.StandardOutput.ReadToEndAsync()
$taskStderr = $taskProcess.StandardError.ReadToEndAsync()
Write-Host "measurement_pid=$($taskProcess.Id) output=$taskOutput"
# Only the task's new process is observed/awaited. No foreground/focus/window manipulation.
# CreateNoWindow hides its console; winit owns its ordinary game window.
$taskOsSamples = [Collections.Generic.List[object]]::new()
while (-not $taskProcess.HasExited) {
    $taskObserved = [NativePerfObservation.WindowReader]::Sample($taskProcess.Id)
    $taskOsSamples.Add(@{ elapsed_ms=$taskWatch.Elapsed.TotalMilliseconds;
        at_utc=[DateTimeOffset]::UtcNow.ToString('o'); foreground_pid=$taskObserved.ForegroundPid;
        windows=$taskObserved.Windows })
    if ($taskProcess.WaitForExit(1000)) { break }
    if ($taskWatch.Elapsed.TotalSeconds -gt $Seconds + 180) {
        [IO.File]::WriteAllText((Join-Path $taskOutput 'window-samples.json'),
            ($taskOsSamples.ToArray() | ConvertTo-Json -Depth 7), $taskUtf8)
        throw "Measurement did not exit; task PID $($taskProcess.Id) remains for diagnosis. Output: $taskOutput"
    }
}
[IO.File]::WriteAllText((Join-Path $taskOutput 'window-samples.json'),
    ($taskOsSamples.ToArray() | ConvertTo-Json -Depth 7), $taskUtf8)
[IO.File]::WriteAllText((Join-Path $taskOutput 'stdout.log'), $taskStdout.GetAwaiter().GetResult(), $taskUtf8)
[IO.File]::WriteAllText((Join-Path $taskOutput 'stderr.log'), $taskStderr.GetAwaiter().GetResult(), $taskUtf8)
if ($taskProcess.ExitCode -ne 0) { throw "Measurement process failed ($($taskProcess.ExitCode)); see $taskOutput" }
if (-not (Test-Path -LiteralPath $taskReportPath)) { throw "Missing runtime report: $taskReportPath" }
$taskReport = Get-Content -LiteralPath $taskReportPath -Raw | ConvertFrom-Json
if (-not $taskReport.measurement_completed) { throw "No completed after-present sample window: $taskReportPath" }
$taskPlaying = @($taskReport.raw_frames | Where-Object { $_.presented -and $_.phase -eq 'Playing' -and -not $_.loading })
$taskFocused = @($taskPlaying | Where-Object { $_.focused })
$taskFraction = if ($taskPlaying.Count) { $taskFocused.Count / $taskPlaying.Count } else { 0 }
$taskForegroundSamples = @($taskOsSamples | Where-Object { $_.foreground_pid -eq $taskProcess.Id }).Count
$taskVisibleSamples = @($taskOsSamples | Where-Object {
    @($_.windows | Where-Object { $_.Visible -and -not $_.Minimized }).Count -gt 0
}).Count
$taskSettingsApplied = $taskReport.vsync -eq [bool]$Vsync
$taskRun = @{
    exe = $taskExe; exe_sha256 = (Get-FileHash -LiteralPath $taskExe -Algorithm SHA256).Hash.ToLowerInvariant()
    data = $taskData; arguments = $taskArguments; pid = $taskProcess.Id
    started_utc = $taskStarted.ToString('o'); ended_utc = [DateTimeOffset]::UtcNow.ToString('o')
    requested_vsync = [bool]$Vsync; reported_vsync = $taskReport.vsync
    settings_applied = $taskSettingsApplied; actual_framebuffer_size = $taskReport.physical_size
    os_client_rect_note = 'Read-only GetClientRect may be DPI virtualized in this observer; framebuffer size is the renderer-reported physical_size.'
    window_samples = $taskOsSamples.Count; foreground_pid_matching_samples = $taskForegroundSamples
    visible_not_minimized_samples = $taskVisibleSamples
    runtime_environment = @{
        WGPU_BACKEND = $taskStart.Environment['WGPU_BACKEND']
        RUST_LOG = $taskStart.Environment['RUST_LOG']
        RAYON_NUM_THREADS = $taskStart.Environment['RAYON_NUM_THREADS']
        RAYON_RS_NUM_CPUS = $taskStart.Environment['RAYON_RS_NUM_CPUS']
        logical_processor_count = [Environment]::ProcessorCount
    }
    focused_playing_fraction = $taskFraction; playing_frames = $taskPlaying.Count
    window_sample_usable = ($taskFraction -ge 0.95 -and $taskReport.stable_playing_after_2s.interval_ms.samples -gt 0 `
        -and $taskForegroundSamples -gt 0 -and $taskVisibleSamples -gt 0 -and $taskSettingsApplied)
    report = $taskReportPath
    scope = 'Release native window; real-time smoke public-command autopilot, no forced focus or human OS-input claim. Headless/capture/simulation dt are not FPS. Smoke victory/restart acceptance is not implied by the measurement deadline.'
}
[IO.File]::WriteAllText((Join-Path $taskOutput 'run.json'), ($taskRun | ConvertTo-Json -Depth 6), $taskUtf8)
if (-not $taskRun.window_sample_usable) {
    Write-Warning 'Insufficient focused Playing frames: do not report this run as native window FPS acceptance.'
}
Write-Host "measurement_completed=true focused_playing_fraction=$taskFraction report=$taskReportPath"
