# Read-only release check. Start LapraShift manually and hide its main window first.
[CmdletBinding()]
param(
    [ValidateRange(1, 2147483647)] [int] $LauncherPid,
    [ValidateRange(0, 600)] [int] $WarmupSeconds = 60,
    [ValidateRange(5, 3600)] [int] $SampleSeconds = 300
)
$ErrorActionPreference = 'Stop'

$launchers = @(Get-Process -Name LapraShift | Where-Object {
    !$LauncherPid -or $_.Id -eq $LauncherPid
})
if ($launchers.Count -ne 1) { throw 'Select one running LapraShift process with -LauncherPid.' }
$launcher = $launchers[0]

function Read-LapraShiftCounters {
    $launcher.Refresh()
    # A tray helper window can still have a handle after the main window is hidden.
    if ($launcher.HasExited -or $launcher.MainWindowTitle -eq 'LapraShift') {
        throw 'Expected the original launcher to remain in the tray.'
    }
    $rows = @(Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "Name LIKE 'msedgewebview2%' OR Name LIKE 'LapraShift%'" -Property IDProcess,CreatingProcessID,WorkingSetPrivate,PercentProcessorTime)
    $ids = @($launcher.Id)
    do {
        $count = $ids.Count
        $ids += @($rows | Where-Object {
            $_.CreatingProcessID -in $ids -and $_.IDProcess -notin $ids
        } | ForEach-Object IDProcess)
    } while ($count -ne $ids.Count)
    $matched = @($rows | Where-Object IDProcess -in $ids)
    if ($matched.Count -lt 2 -or $launcher.Id -notin $matched.IDProcess -or
        $null -in $matched.WorkingSetPrivate -or $null -in $matched.PercentProcessorTime) {
        throw 'Incomplete launcher and WebView2 counter set.'
    }
    [pscustomobject]@{
        Ids = ($matched.IDProcess | Sort-Object) -join ','
        Processes = $matched.Count
        PrivateMB = ($matched | Measure-Object WorkingSetPrivate -Sum).Sum / 1000000
        CpuSeconds = ($matched | Measure-Object PercentProcessorTime -Sum).Sum / 10000000
    }
}

$initial = Read-LapraShiftCounters
Write-Verbose "PID $($launcher.Id), $($initial.Processes) processes. Warming up."
Start-Sleep -Seconds $WarmupSeconds
$clock = [Diagnostics.Stopwatch]::StartNew()
$start = Read-LapraShiftCounters
$samples = for ($i = 1; $i -le $SampleSeconds; $i++) {
    $remaining = 1000 * $i - $clock.ElapsedMilliseconds
    if ($remaining -gt 0) { Start-Sleep -Milliseconds $remaining }
    Read-LapraShiftCounters
}
$duration = $clock.Elapsed.TotalSeconds
$memory = @($samples.PrivateMB | Sort-Object)
$stable = @($samples | Where-Object Ids -ne $start.Ids).Count -eq 0
$delta = $samples[-1].CpuSeconds - $start.CpuSeconds
[pscustomobject]@{
    LauncherPid = $launcher.Id
    WarmupSeconds = $WarmupSeconds
    Samples = $samples.Count
    ElapsedSeconds = [math]::Round($duration, 2)
    StableTree = $stable
    ProcessesAtStart = $start.Processes
    P95PrivateMB = [math]::Round($memory[[math]::Ceiling(0.95 * $memory.Count) - 1], 2)
    PeakPrivateMB = [math]::Round($memory[-1], 2)
    # A changed tree invalidates endpoint subtraction. Do not report a false zero.
    CpuOneCorePercent = if ($stable -and $delta -ge 0) { [math]::Round($delta * 100 / $duration, 4) }
}
