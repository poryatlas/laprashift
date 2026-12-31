#requires -Version 7.3
# Exercise the packager with an isolated source tree and inert executable fixtures.
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Requires Windows file sharing semantics.' }
$tests = Join-Path (Split-Path $PSScriptRoot) 'target\local-tools\package-qa'
$id = [guid]::NewGuid().ToString('N')
$fixture = (New-Item -Path (Join-Path $tests $id) -ItemType Directory).FullName
$packager = "$fixture\tools\package-windows-preview.ps1"
$relative = '.\out [测试]\'
$archive = Join-Path $fixture $relative
$package = 'LapraShift-0.4.0-rc.9-windows-x64'
$checksum = 'LapraShift-0.4.0-rc.9-SHA256SUMS.txt'
$originalDirectory = [Environment]::CurrentDirectory

function Get-Item([string] $LiteralPath, [switch] $Force) {
    $entry = Microsoft.PowerShell.Management\Get-Item -LiteralPath $LiteralPath -Force:$Force
    if ($entry.Extension -eq '.exe') {
        return @{ VersionInfo = @{ ProductVersion = '0.4.0-rc.9' }; LastWriteTimeUtc = $entry.LastWriteTimeUtc }
    }
    $entry
}

# Stand in for the notice and icon tools. Simulate a second publisher after preflight.
$LASTEXITCODE = 0
function node {
    if ($args[1] -eq '--write') {
        foreach ($file in 'LICENSE','credits.txt','THIRD-PARTY.txt','vue-LICENSE.txt','lucide-LICENSE.txt','tauri-api-LICENSE.txt') {
            Set-Content -LiteralPath (Join-Path $args[2] $file) -Value $file
        }
    } elseif (($args[1] -eq '--check' -and $scenario -eq 'license') -or
        ($args[0] -like '*check-windows-icons.mjs' -and $scenario -eq 'validation')) {
        Write-Error "Synthetic failure in $fixture" -ErrorAction Continue
        Set-Variable -Scope 1 -Name LASTEXITCODE -Value 1
    } elseif ($args[0] -like '*check-windows-icons.mjs') {
        if ($scenario -eq 'collision') { Set-Content -LiteralPath (Join-Path $archive $checksum) -Value 'existing' }
    }
}

function Confirm-PackageFailure([string] $Pattern) {
    $reported = [System.Collections.Generic.List[string]]::new()
    try { & $packager -ArchiveDirectory $relative 2>&1 | ForEach-Object { $reported.Add([string]$_) } }
    catch {
        if ($_.Exception.Message.Contains($id) -or ($reported -match $id)) {
            throw 'Package failure exposed a local path.'
        }
        if ($_.Exception.Message -notmatch $Pattern -and $_.FullyQualifiedErrorId -notmatch $Pattern) { throw }
        return
    }
    throw "Expected failure matching $Pattern."
}

Push-Location -LiteralPath $fixture
try {
    foreach ($path in 'tools','docs','apps\desktop\src-tauri','apps\desktop\dist\assets','apps\chrome-extension','target\release') {
        $null = New-Item -Path $path -ItemType Directory
    }
    [Environment]::CurrentDirectory = "$fixture\tools"
    Copy-Item -LiteralPath "$PSScriptRoot\package-windows-preview.ps1" -Destination $packager
    Set-Content -LiteralPath 'apps\desktop\package.json' -Value '{"version":"0.4.0-rc.9"}'
    Set-Content -LiteralPath 'apps\desktop\dist\assets\index-test.js' -Value '0.4.0-rc.9 2026-01-01T00:00:00.000Z'
    foreach ($path in 'docs\progress.md','docs\windows-preview.md','apps\desktop\src-tauri\laprashift-chrome.json',
        'target\release\laprashift.exe','target\release\laprashift-chrome.exe','target\release\WebView2Loader.dll') {
        Set-Content -LiteralPath $path -Value $path
    }
    foreach ($file in 'background.js','bridge.mjs','popup.css','popup.html','popup.js','profile.mjs','protection.mjs','recovery.mjs') {
        Set-Content -LiteralPath "apps\chrome-extension\$file" -Value $file
    }
    $manifestPath = 'apps\chrome-extension\manifest.json'
    Set-Content -LiteralPath $manifestPath -Value '{"version_name":"0.4.0-rc.9","version":"0.4.0.18"}'
    Confirm-PackageFailure 'Chrome extension version mismatch'
    Set-Content -LiteralPath $manifestPath -Value '{"version_name":"0.4.0-rc.9","version":"0.4.0.19"}'

    $scenario = 'license'
    Confirm-PackageFailure 'License check failed'
    $scenario = 'validation'
    Confirm-PackageFailure 'Icon check failed'
    if (Get-ChildItem -LiteralPath $archive -Force) { throw 'Validation left partial output.' }
    $scenario = 'collision'
    Confirm-PackageFailure 'Archive publication failed'
    $listPath = Join-Path $archive $checksum
    if (@(Get-ChildItem -LiteralPath $archive -Force).Count -ne 1 -or (Get-Content -LiteralPath $listPath) -ne 'existing') {
        throw 'Publish rollback changed the competing file or left partial output.'
    }
    Confirm-PackageFailure 'Archive output already exists'
    Remove-Item -LiteralPath $listPath
    $scenario = 'retry'
    $record = & $packager -ArchiveDirectory $relative
    $digest = (Get-FileHash -LiteralPath (Join-Path $archive "$package.zip")).Hash.ToLowerInvariant()
    if ($record -cne "$digest  $package.zip" -or $record -cne (Get-Content -LiteralPath $listPath) -or
        @(Get-ChildItem -LiteralPath $archive -Force).Count -ne 3 -or
        @(Get-ChildItem -LiteralPath (Join-Path $archive $package) -File -Recurse).Count -ne 22) { throw 'Bad archive output.' }
    Confirm-PackageFailure 'Archive output already exists'
    'Windows preview packaging checks passed.'
} finally {
    [Environment]::CurrentDirectory = $originalDirectory
    Pop-Location
    $folder = Get-Item -LiteralPath $fixture
    if ($folder.Parent.FullName -ne $tests -or $folder.Name -cne $id -or
        $folder.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected test folder.' }
    Remove-Item -LiteralPath $folder.FullName -Recurse -Force
}
