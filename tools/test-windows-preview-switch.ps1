#requires -Version 7.3
# Exercise the switcher using only inert test files. No installed program is run.
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Requires Windows file sharing semantics.' }
$scriptPath = Join-Path $PSScriptRoot 'switch-windows-preview.ps1'
$temp = (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName.TrimEnd('\')
$root = (New-Item -ItemType Directory -Path (Join-Path $temp ('LapraShift-switch-' + [guid]::NewGuid().ToString('N')))).FullName
$install = Join-Path $root 'Windows [测试 1]'
$from = '0.4.0-rc.8'
$to = '0.4.0-rc.9'
$options = @{ InstallDirectory = $install; ArchiveDirectory = $root; From = $from; To = $to }
$reverse = @{ InstallDirectory = $install; ArchiveDirectory = $root; From = $to; To = $from }

# Simulate only the test installation, without inspecting or starting real applications.
$runningPath = $null
function Get-Process {
    [CmdletBinding()] param([string[]] $Name)
    if ($runningPath -and [IO.Path]::GetFileNameWithoutExtension($runningPath) -in $Name) {
        [pscustomobject]@{ Path = $runningPath }
    }
}

function New-TestPackage([string] $Version, [string] $Marker = $Version) {
    $name = "LapraShift-$Version"
    $dir = Join-Path $root "$name-windows-x64"
    $null = New-Item -ItemType Directory -Path "$dir\chrome-extension" -Force
    $files = @(
        'LapraShift.exe','laprashift-chrome.exe','laprashift-chrome.json','WebView2Loader.dll',
        'credits.txt','lucide-LICENSE.txt','tauri-api-LICENSE.txt','THIRD-PARTY.txt',
        'vue-LICENSE.txt','使用说明.txt','进展摘要.md'
    )
    foreach ($file in $files) { Set-Content -LiteralPath "$dir\$file" -Value "LapraShift $Version" }
    Set-Content -LiteralPath "$dir\LICENSE" -Value 'Same license across releases'
    Set-Content -LiteralPath "$dir\VERSION.txt" -Value "LapraShift $Marker"
    foreach ($file in 'manifest.json','background.js','bridge.mjs','popup.css','popup.html','popup.js','profile.mjs','protection.mjs','recovery.mjs') {
        Set-Content -LiteralPath "$dir\chrome-extension\$file" -Value $Version
    }
    [IO.Compression.ZipFile]::CreateFromDirectory($dir, "$dir.zip", 'Optimal', $true, [Text.Encoding]::UTF8)
    $hash = (Get-FileHash -LiteralPath "$dir.zip").Hash.ToLowerInvariant()
    Set-Content -LiteralPath "$root\$name-SHA256SUMS.txt" -Value "$hash  $name-windows-x64.zip"
    return $dir
}

function Confirm-TestInstallation([string] $Expected) {
    foreach ($file in Get-ChildItem -LiteralPath $Expected -Recurse -File) {
        $actual = Join-Path $install $file.FullName.Substring($Expected.Length + 1)
        if ((Get-FileHash -LiteralPath $actual).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
            throw "Unexpected contents of $actual."
        }
    }
    if ((Get-FileHash -LiteralPath "$install\pi\keep.txt").Hash -ne $piHash) { throw 'Pi data changed.' }
    if (Get-ChildItem -LiteralPath $install -Recurse -Filter '*.partial') { throw 'Staging file left behind.' }
}

function Confirm-SwitchFailure([scriptblock] $Action, [string] $Pattern) {
    try { & $Action }
    catch {
        if ($_.Exception.Message -notmatch $Pattern -and $_.FullyQualifiedErrorId -notmatch $Pattern) { throw }
        return
    }
    throw "Expected failure matching $Pattern."
}

try {
    $packages = @{}
    $older = @('0.4.0-preview.9','0.4.0-rc.2','0.4.0-rc.3','0.4.0-rc.4','0.4.0-rc.5','0.4.0-rc.6','0.4.0-rc.7')
    foreach ($version in ($older + @($from,$to,'0.4.0','0.4.1','0.4.12'))) {
        $packages[$version] = New-TestPackage $version
    }
    $old = $packages[$from]
    $new = $packages[$to]
    Copy-Item -LiteralPath $old -Destination $install -Recurse
    $null = New-Item -ItemType Directory -Path "$install\pi"
    Set-Content -LiteralPath "$install\pi\keep.txt" -Value 'keep'
    $piHash = (Get-FileHash -LiteralPath "$install\pi\keep.txt").Hash
    foreach ($exe in 'LapraShift.exe','laprashift-chrome.exe') {
        $runningPath = Join-Path $install $exe
        Confirm-SwitchFailure {
            & $scriptPath -From $from -To 0.4.0-preview.9 -InstallDirectory "$install\" -ArchiveDirectory $root -WhatIf
        } 'Exit LapraShift'
    }
    $runningPath = $null
    & $scriptPath -From $from -To 0.4.0-preview.9 -InstallDirectory "$install\" -ArchiveDirectory $root -WhatIf
    foreach ($invalid in @(
        '0.4.0-rc.3\child','0.4.1/child',"0.4.0`n",'0.4.1 ','0.4','0.4.01','0.4.0-rc.03',
        '0.4.0-beta.1','0.4.0-RC.4','0.4.0-rc.0','0.4.0-preview.0','0.4.1-rc.1','0.4.1-preview.1','0.4.0+build',
        '0.3.9','0.5.0','0.5.0-preview.1','1.4.0'
    )) {
        Confirm-SwitchFailure { & $scriptPath @options -To $invalid -WhatIf } 'ParameterArgumentValidationError'
        Confirm-SwitchFailure { & $scriptPath @options -From $invalid -WhatIf } 'ParameterArgumentValidationError'
    }
    Confirm-SwitchFailure { & $scriptPath @options -From $to -WhatIf } 'two different'
    Confirm-SwitchFailure { & $scriptPath @options -From '0.4.0' -To '0.4.0' -WhatIf } 'two different'
    # A valid archive digest cannot substitute for a matching version marker.
    $null = New-TestPackage '0.4.2' -Marker '0.4.1'
    Confirm-SwitchFailure { & $scriptPath @options -To '0.4.2' -WhatIf } 'Unexpected version marker'
    & $scriptPath @options -WhatIf
    Confirm-TestInstallation $old

    # Make the second-to-last replacement fail. Earlier changes must roll back.
    $lock = [IO.File]::Open("$install\LapraShift.exe", 'Open', 'Read', 'Read')
    try { Confirm-SwitchFailure { & $scriptPath @options -WarningAction SilentlyContinue } 'Move' }
    finally { $lock.Dispose() }
    Confirm-TestInstallation $old

    Add-Content -LiteralPath "$install\credits.txt" -Value 'foreign'
    Confirm-SwitchFailure { & $scriptPath @options -Resume } 'Unrecognized installation file'
    Copy-Item -LiteralPath "$old\credits.txt" -Destination "$install\credits.txt" -Force
    Copy-Item -LiteralPath "$new\LapraShift.exe" -Destination "$install\LapraShift.exe" -Force
    Confirm-SwitchFailure { & $scriptPath @options } 'Unrecognized installation file'
    & $scriptPath @reverse -Resume
    Confirm-TestInstallation $old
    Copy-Item -LiteralPath "$new\LapraShift.exe" -Destination "$install\LapraShift.exe" -Force
    & $scriptPath @options -Resume
    Confirm-TestInstallation $new
    # An unchanged file can be read but must never be replaced in either direction.
    $license = [IO.File]::Open("$install\LICENSE", 'Open', 'Read', 'Read')
    try {
        & $scriptPath @reverse
        Confirm-TestInstallation $old
        & $scriptPath @options
        Confirm-TestInstallation $new
    } finally { $license.Dispose() }

    # Exercise both directions across preview, RC, stable and patch boundaries.
    $current = $to
    $roundTrip = @('0.4.0','0.4.1','0.4.12','0.4.1','0.4.0',$to,$from) +
        $older[($older.Count - 1)..1] + $older + @($from,$to)
    foreach ($next in $roundTrip) {
        & $scriptPath @options -From $current -To $next
        Confirm-TestInstallation $packages[$next]
        $current = $next
    }

    # Finish and undo an interrupted RC-to-stable switch using the same two archives.
    $stable = $packages['0.4.0']
    Copy-Item -LiteralPath "$stable\LapraShift.exe" -Destination "$install\LapraShift.exe" -Force
    Confirm-SwitchFailure { & $scriptPath @options -From $to -To '0.4.0' } 'Unrecognized installation file'
    & $scriptPath @options -From $to -To '0.4.0' -Resume
    Confirm-TestInstallation $stable

    # Simulate interruption just before the final VERSION.txt replacement.
    Copy-Item -LiteralPath "$new\VERSION.txt" -Destination "$install\VERSION.txt" -Force
    Confirm-SwitchFailure { & $scriptPath @options -From '0.4.0' -To $to } 'Unrecognized installation file VERSION\.txt'
    & $scriptPath @options -From $to -To '0.4.0' -Resume
    Confirm-TestInstallation $stable
    Copy-Item -LiteralPath "$new\VERSION.txt" -Destination "$install\VERSION.txt" -Force
    & $scriptPath @options -From '0.4.0' -To $to -Resume
    Confirm-TestInstallation $new

    & $scriptPath @options -From $to -To '0.4.0'
    Copy-Item -LiteralPath "$new\LapraShift.exe" -Destination "$install\LapraShift.exe" -Force
    & $scriptPath @options -From '0.4.0' -To $to -Resume
    Confirm-TestInstallation $new

    Add-Content -LiteralPath "$new.zip" -Value 'changed'
    Confirm-SwitchFailure { & $scriptPath @options -Resume } 'Bad digest'
    Confirm-TestInstallation $new
    'Windows preview switch checks passed.'
} finally {
    $folder = Get-Item -LiteralPath $root
    if ($folder.Parent.FullName -ne $temp -or $folder.Name -notmatch '^LapraShift-switch-[a-f0-9]{32}$' -or
        $folder.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint) -or
        $folder.FullName -ne [IO.Path]::GetFullPath($root)) { throw 'Unexpected test folder.' }
    if (Get-ChildItem -LiteralPath $root -Recurse -Force | Where-Object {
        $_.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)
    }) { throw 'Unexpected link in test folder.' }
    Remove-Item -LiteralPath $folder.FullName -Recurse -Force
}
