# Build the frontend, then cargo test --locked -p laprashift --release --features native-smoke --test native_smoke --no-run
# .\tools\measure-windows-perf.ps1 -Executable <printed native_smoke.exe path>
# Every scenario uses its own invisible WebView2 profile. "foreground" only
# simulates Vue visibility. "tray" and "monitor" request the normal low-memory
# policy without installing a shell icon. Visible-window and five-minute
# release acceptance measurements require separate runs.
# monitor uses 64 synthetic flows, one app and four nodes every 5 seconds,
# plus TCP to its own loopback listener every 30 seconds. The native fixture
# reopens both temporary archives and verifies their contents on completion.
# -ComparePolling adds a second window of the same duration with no interim
# CIM reads. Use it for idle scenarios. The same process is older in this
# second window, and matching endpoints cannot detect transient children.
# For an eight-hour run use -Scenario monitor -SampleSeconds 28800 -IntervalSeconds 60.
# Optional progress is newline-delimited JSON with counters only, never PIDs.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string] $Executable,
    [ValidateRange(0, 300)] [int] $WarmupSeconds = 8,
    [ValidateRange(5, 86400)] [int] $SampleSeconds = 35,
    [ValidateRange(1, 300)] [int] $IntervalSeconds = 1,
    [string] $ProgressFile,
    [ValidateSet('foreground', 'tray', 'monitor')]
    [string[]] $Scenario = @('foreground', 'tray', 'monitor'),
    [switch] $ComparePolling
)
$ErrorActionPreference = 'Stop'
if ($SampleSeconds % $IntervalSeconds -ne 0 -or $SampleSeconds / $IntervalSeconds -notin (5..1800)) {
    throw 'Choose an exact number of intervals between 5 and 1800.'
}
if ($ComparePolling -and 'monitor' -in $Scenario) {
    throw 'Use -ComparePolling with -Scenario foreground or tray.'
}
$fixture = Get-Item -LiteralPath $Executable
if ($fixture.Name -notmatch '^native_smoke(-[a-f0-9]+)?\.exe$' -or $fixture.PSIsContainer) {
    throw 'Expected the native_smoke.exe test binary, never the production launcher.'
}

function Read-LapraPerfCounters([Diagnostics.Process] $Launcher) {
    $filter = "IDProcess=$($Launcher.Id) OR Name LIKE 'msedgewebview2%'"
    $fields = 'IDProcess','CreatingProcessID','ElapsedTime','WorkingSetPrivate','PrivateBytes','WorkingSet','PercentProcessorTime'
    $rows = @(Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Process -Filter $filter -Property $fields -Verbose:$false)
    $ids = @($Launcher.Id)
    do {
        $count = $ids.Count
        $ids += @($rows | Where-Object {
            $_.CreatingProcessID -in $ids -and $_.IDProcess -notin $ids
        } | ForEach-Object IDProcess)
    } while ($count -ne $ids.Count)
    $tree = @($rows | Where-Object IDProcess -in $ids | Sort-Object IDProcess)
    if ($Launcher.HasExited -or $tree.Count -lt 2 -or $Launcher.Id -notin $tree.IDProcess -or
        $null -in $tree.WorkingSetPrivate -or $null -in $tree.WorkingSet -or $null -in $tree.PrivateBytes -or
        $null -in $tree.ElapsedTime -or $null -in $tree.PercentProcessorTime) {
        throw 'Incomplete native_smoke and WebView2 counter set.'
    }
    $native = $tree | Where-Object IDProcess -eq $Launcher.Id
    [pscustomobject]@{
        # Raw ElapsedTime stores the start timestamp. Detect reused PIDs too.
        Identity = ($tree | ForEach-Object { "$($_.IDProcess)-$($_.ElapsedTime)" }) -join ','
        Count = $tree.Count
        PrivateMB = ($tree | Measure-Object WorkingSetPrivate -Sum).Sum / 1000000
        # A trimmed working set can hide growth in private committed memory.
        PrivateCommitMB = ($tree | Measure-Object PrivateBytes -Sum).Sum / 1000000
        HostPrivateCommitMB = $native.PrivateBytes / 1000000
        WorkingSetMB = ($tree | Measure-Object WorkingSet -Sum).Sum / 1000000
        CpuSeconds = ($tree | Measure-Object PercentProcessorTime -Sum).Sum / 10000000
        HostCpuSeconds = $native.PercentProcessorTime / 10000000
    }
}

function Measure-LapraPerfScenario([string] $Mode) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $fixture.FullName
    $start.Arguments = "--perf $Mode"
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WindowStyle = 'Hidden'
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    # Cargo's GNU build places WebView2Loader.dll in the profile root,
    # several levels above the test executable. Only affect this child.
    for ($dir = $fixture.Directory; $dir; $dir = $dir.Parent) {
        if ($dir.Name -in @('release', 'debug')) {
            if (Test-Path -LiteralPath (Join-Path $dir.FullName 'WebView2Loader.dll')) {
                $start.WorkingDirectory = $dir.FullName
                $start.EnvironmentVariables['PATH'] = $dir.FullName + ';' + $env:PATH
            }
            break
        }
    }
    $profilePath = Join-Path ([IO.Path]::GetTempPath()) ("laprashift-perf-" + [guid]::NewGuid().ToString('N'))
    $start.EnvironmentVariables['WEBVIEW2_USER_DATA_FOLDER'] = $profilePath
    $launcher = $null
    $directory = New-Item -ItemType Directory -Path $profilePath
    try {
        $launcher = [Diagnostics.Process]::Start($start)
        $ready = $launcher.StandardOutput.ReadLineAsync()
        if (!$ready.Wait(45000) -or $ready.Result -ne 'PERF_READY') {
            throw "Hidden $Mode fixture failed to become ready."
        }
        Write-Verbose "$Mode fixture PID $($launcher.Id) ready."
        Start-Sleep -Seconds $WarmupSeconds
        $first = Read-LapraPerfCounters $launcher
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $previous = $first
        $elapsed = 0.0
        $stableSeconds = 0.0
        $cpu = 0.0
        $nativeCpu = 0.0
        $stable = $true
        $longest = 0.0
        $samples = for ($i = 1; $i -le $SampleSeconds / $IntervalSeconds; $i++) {
            $remaining = 1000 * $IntervalSeconds * $i - $clock.ElapsedMilliseconds
            if ($remaining -gt 0) { Start-Sleep -Milliseconds $remaining }
            $current = Read-LapraPerfCounters $launcher
            $now = $clock.Elapsed.TotalSeconds
            $gap = $now - $elapsed
            $longest = [math]::Max($longest, $gap)
            if ($progressWriter) {
                $progressWriter.WriteLine(([ordered]@{
                    Scenario = $Mode
                    ElapsedSeconds = [math]::Round($now, 3)
                    GapSeconds = [math]::Round($gap, 3)
                    PrivateMB = [math]::Round($current.PrivateMB, 2)
                    PrivateCommitMB = [math]::Round($current.PrivateCommitMB, 2)
                    HostPrivateCommitMB = [math]::Round($current.HostPrivateCommitMB, 2)
                    SameTree = $current.Identity -eq $previous.Identity
                    Processes = $current.Count
                } | ConvertTo-Json -Compress))
            }
            # Never let a delayed counter query consume the next sample slot.
            # This also applies to the five-minute idle budget measurement.
            if ($gap -gt 2 * $IntervalSeconds -or $now -ge ($i + 1) * $IntervalSeconds) {
                throw 'Continuity lost. Discard this run instead of backfilling samples.'
            }
            $delta = $current.CpuSeconds - $previous.CpuSeconds
            if ($current.Identity -eq $previous.Identity -and $delta -ge 0) {
                $stableSeconds += $now - $elapsed
                $cpu += $delta
                $nativeCpu += $current.HostCpuSeconds - $previous.HostCpuSeconds
            } else {
                $stable = $false
            }
            $previous = $current
            $elapsed = $now
            $current
        }
        if ($ComparePolling) {
            # Reuse the last sample as the baseline. Only the final endpoint
            # requires another CIM query.
            Start-Sleep -Seconds $SampleSeconds
            $last = Read-LapraPerfCounters $launcher
            $quietSeconds = $clock.Elapsed.TotalSeconds - $elapsed
            $quietHost = $last.HostCpuSeconds - $previous.HostCpuSeconds
            $quietCpu = $last.CpuSeconds - $previous.CpuSeconds
            $same = $last.Identity -eq $previous.Identity
            $quietWebSeconds = [math]::Round($quietCpu - $quietHost, 7)
            $valid = $same -and $quietWebSeconds -ge 0
            $quietTotal = if ($valid) { [math]::Round($quietCpu * 100 / $quietSeconds, 4) }
            $quietWeb = if ($valid) { [math]::Round($quietWebSeconds * 100 / $quietSeconds, 4) }
        }
        $launcher.StandardInput.WriteLine('stop')
        if (!$launcher.WaitForExit(10000) -or $launcher.ExitCode -ne 0) {
            throw "Hidden $Mode fixture did not shut down cleanly."
        }
        $done = $launcher.StandardOutput.ReadLine()
        if ($done -notmatch '^PERF_DONE (\d+) (\d+)$') {
            throw 'Missing final service checks.'
        }
        $ticks = [int] $Matches[1]
        $probes = [int] $Matches[2]
        # PERF_DONE counts committed samples, including warmup. Require at
        # least 98% of the full periods in the measured window alone.
        if ($Mode -eq 'monitor' -and (
            $ticks -lt [math]::Ceiling(0.98 * [math]::Floor($SampleSeconds / 5)) -or
            $probes -lt [math]::Ceiling(0.98 * [math]::Floor($SampleSeconds / 30))
        )) {
            throw 'Insufficient persisted monitoring samples.'
        }
        $privateMB = @($samples.PrivateMB | Sort-Object)
        $committed = @($samples.PrivateCommitMB | Sort-Object)
        $workingSetMB = @($samples.WorkingSetMB | Sort-Object)
        $p95 = [math]::Ceiling(0.95 * $samples.Count) - 1
        # One logical core = 100%. Leave the full-window value absent on
        # churn. Give stable intervals separately with their coverage.
        $partialCpu = if ($stableSeconds -gt 0) { [math]::Round($cpu * 100 / $stableSeconds, 4) }
        $fullCpu = if ($stable) { $partialCpu }
        # The launcher handle stays valid across WebView2 child turnover.
        # Stable group values refer to exactly the same intervals as the tree.
        $nativeFull = $previous.HostCpuSeconds - $first.HostCpuSeconds
        $nativePartial = if ($stableSeconds -gt 0) { [math]::Round($nativeCpu * 100 / $stableSeconds, 4) }
        $webPartial = if ($stableSeconds -gt 0) { [math]::Round(($cpu - $nativeCpu) * 100 / $stableSeconds, 4) }
        $webFull = if ($stable) { $webPartial }
        $result = [ordered]@{
            Scenario = $Mode
            WarmupSeconds = $WarmupSeconds
            Samples = $samples.Count
            IntervalSeconds = $IntervalSeconds
            LongestGapSeconds = [math]::Round($longest, 3)
            ElapsedSeconds = [math]::Round($elapsed, 3)
            ProcessesAtStart = $first.Count
            StableTree = $stable
            CpuOneCorePercent = $fullCpu
            StableSeconds = [math]::Round($stableSeconds, 3)
            StableCpuOneCorePercent = $partialCpu
            HostCpuOneCorePercent = [math]::Round($nativeFull * 100 / $elapsed, 4)
            WebView2CpuOneCorePercent = $webFull
            StableHostCpuOneCorePercent = $nativePartial
            StableWebView2CpuOneCorePercent = $webPartial
            MedianPrivateMB = [math]::Round(($privateMB[[math]::Floor(($samples.Count - 1) / 2)] + $privateMB[[math]::Floor($samples.Count / 2)]) / 2, 2)
            P95PrivateMB = [math]::Round($privateMB[$p95], 2)
            PeakPrivateMB = [math]::Round($privateMB[-1], 2)
            P95PrivateCommitMB = [math]::Round($committed[$p95], 2)
            PeakPrivateCommitMB = [math]::Round($committed[-1], 2)
            # WorkingSet also counts shared pages in each process.
            P95WorkingSetMB = [math]::Round($workingSetMB[$p95], 2)
            PeakWorkingSetMB = [math]::Round($workingSetMB[-1], 2)
            TrafficTicksIncludingWarmup = $ticks
            LoopbackProbesIncludingWarmup = $probes
        }
        if ($ComparePolling) {
            $result.QuietSeconds = [math]::Round($quietSeconds, 3)
            $result.QuietEndpointsMatch = $same
            $result.QuietCpuOneCorePercent = $quietTotal
            $result.QuietHostCpuOneCorePercent = [math]::Round($quietHost * 100 / $quietSeconds, 4)
            $result.QuietWebView2CpuOneCorePercent = $quietWeb
        }
        [pscustomobject] $result
    } finally {
        if ($launcher) {
            if (!$launcher.HasExited) {
                # A failed measurement still needs a normal fixture shutdown.
                # EOF alone makes the native test report an unrelated panic.
                try { $launcher.StandardInput.WriteLine('stop') } catch [IO.IOException] { }
                $launcher.StandardInput.Close()
                if (!$launcher.WaitForExit(5000)) {
                    $launcher.Kill()
                    [void] $launcher.WaitForExit(5000)
                }
            }
            $launcher.Dispose()
        }
        # Only our freshly created, uniquely named profile can be removed.
        # WebView2 can retain file handles briefly after the host exits.
        for ($i = 0; $i -lt 20 -and (Test-Path -LiteralPath $profilePath); $i++) {
            $target = Get-Item -LiteralPath $profilePath -Force
            if ($target.FullName -ne $directory.FullName -or
                $target.FullName -ne [IO.Path]::GetFullPath($profilePath) -or
                ($target.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
                throw 'Unexpected test directory, skipping cleanup.'
            }
            try {
                Remove-Item -LiteralPath $target.FullName -Recurse -Force
                break
            } catch {
                if ($i -eq 19) { throw }
                Start-Sleep -Milliseconds 250
            }
        }
    }
}

$progressWriter = $null
try {
    if ($ProgressFile) {
        $path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($ProgressFile)
        $stream = [IO.File]::Open($path, 'CreateNew', 'Write', 'Read')
        $progressWriter = [IO.StreamWriter]::new($stream)
        $progressWriter.AutoFlush = $true
    }
    foreach ($mode in $Scenario) {
        Measure-LapraPerfScenario $mode.ToLowerInvariant()
    }
} finally {
    if ($progressWriter) { $progressWriter.Dispose() }
}
