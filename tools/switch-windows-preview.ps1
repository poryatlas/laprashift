#requires -Version 7.3
# Run against two trusted local release archives and their SHA256SUMS files.
# Only the portable package is switched. The optional pi/ and user data are out of scope.
# Allow 0.4.x releases and only the original 0.4.0 preview and RC series.
[CmdletBinding(SupportsShouldProcess)]
param(
    [Parameter(Mandatory)]
    [ValidatePattern('^0\.4\.(?:0|(?:0-(?:preview|rc)\.)?[1-9][0-9]*)\z', Options = 'None')]
    [string] $From,
    [Parameter(Mandatory)]
    [ValidatePattern('^0\.4\.(?:0|(?:0-(?:preview|rc)\.)?[1-9][0-9]*)\z', Options = 'None')]
    [string] $To,
    [string] $InstallDirectory = (Join-Path $PSScriptRoot '..\Windows'),
    [string] $ArchiveDirectory = $PSScriptRoot,
    [switch] $Resume
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows -or $From -eq $To) { throw 'Expected Windows and two different supported 0.4 versions.' }
$files = @(
    'credits.txt','LICENSE','lucide-LICENSE.txt','tauri-api-LICENSE.txt','THIRD-PARTY.txt',
    'vue-LICENSE.txt','WebView2Loader.dll','使用说明.txt','进展摘要.md',
    'chrome-extension/background.js','chrome-extension/bridge.mjs','chrome-extension/manifest.json',
    'chrome-extension/popup.css','chrome-extension/popup.html','chrome-extension/popup.js',
    'chrome-extension/profile.mjs','chrome-extension/protection.mjs','chrome-extension/recovery.mjs',
    'laprashift-chrome.json','laprashift-chrome.exe','LapraShift.exe','VERSION.txt'
)

function Get-PreviewItem([string] $Path, [bool] $Directory) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.PSProvider.Name -ne 'FileSystem' -or $item.PSIsContainer -ne $Directory -or
        $item.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected link or item type.' }
    return $item
}

function Read-PreviewPackage([string] $Version) {
    $name = "LapraShift-$Version"
    $root = "$name-windows-x64"
    $zipFile = Get-PreviewItem (Join-Path $ArchiveDirectory "$root.zip") $false
    $list = Get-PreviewItem (Join-Path $ArchiveDirectory "$name-SHA256SUMS.txt") $false
    $stream = [IO.File]::Open($zipFile.FullName, 'Open', 'Read', 'Read')
    try {
        $digest = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream))
        if ("$digest  $root.zip" -notin [IO.File]::ReadAllLines($list.FullName)) { throw "Bad digest for $root." }
        $stream.Position = 0
        $zip = [IO.Compression.ZipArchive]::new($stream)
        try {
            if ($zip.Entries.Count -ne $files.Count) { throw 'Unrecognized package layout.' }
            $package = @{}
            foreach ($file in $files) {
                $entry = $zip.GetEntry("$root/$file")
                if (!$entry -or $entry.Length -gt 64MB) { throw "Missing or oversized file $file." }
                $inputStream = $entry.Open()
                try {
                    $data = [byte[]]::new($entry.Length)
                    $inputStream.ReadExactly($data, 0, $data.Length)
                    if ($inputStream.ReadByte() -ne -1) { throw "Size mismatch for $file." }
                    $package[$file] = @{
                        Data = $data
                        Hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($data))
                    }
                } finally { $inputStream.Dispose() }
            }
            $marker = [Text.Encoding]::UTF8.GetString($package['VERSION.txt'].Data).Split([char]10)[0].TrimEnd([char]13)
            if ($marker -ne "LapraShift $Version") { throw 'Unexpected version marker.' }
            return $package
        } finally { $zip.Dispose() }
    } finally { $stream.Dispose() }
}

$folder = Get-PreviewItem $InstallDirectory $true
for ($parent = $folder.Parent; $parent; $parent = $parent.Parent) {
    if ([IO.File]::GetAttributes($parent.FullName).HasFlag([IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected parent link.' }
}
# A trailing separator must not change process matching or the per-installation mutex.
$root = [IO.Path]::TrimEndingDirectorySeparator($folder.FullName)
function Confirm-PreviewIdle {
    $active = Get-Process -Name 'LapraShift','laprashift-chrome' -ErrorAction SilentlyContinue
    foreach ($process in $active) {
        if (!$process.Path -or [IO.Path]::GetDirectoryName($process.Path) -eq $root) {
            throw 'Exit LapraShift and its connector normally before switching.'
        }
    }
}

function Get-PreviewHash([string] $File) {
    $null = Get-PreviewItem $root $true
    $null = Get-PreviewItem (Join-Path $root 'chrome-extension') $true
    $item = Get-PreviewItem (Join-Path $root $File) $false
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $item.FullName).Hash
}

function Set-PreviewFile([string] $File, $Before, $After) {
    Confirm-PreviewIdle
    if ((Get-PreviewHash $File) -ne $Before.Hash) { throw "Installation changed at $File." }
    $path = Join-Path $root $File
    $tmp = "$path.$([guid]::NewGuid().ToString('N')).partial"
    $out = [IO.File]::Open($tmp, 'CreateNew', 'Write', 'None')
    try {
        try {
            $out.Write($After.Data, 0, $After.Data.Length)
            $out.Flush($true)
        } finally { $out.Dispose() }
        Confirm-PreviewIdle
        if ((Get-PreviewHash $File) -ne $Before.Hash) { throw "Installation changed at $File." }
        [IO.File]::Move($tmp, $path, $true)
    } finally {
        if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Force }
    }
}

# Hold the lock through preflight, replacement, verification and any rollback.
$identity = [Text.Encoding]::UTF8.GetBytes($root.ToUpperInvariant())
$id = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($identity))
$lock = [Threading.Mutex]::new($false, "Local\LapraShift-Preview-$id")
$acquired = $false
try {
    try { $acquired = $lock.WaitOne(0) }
    catch [Threading.AbandonedMutexException] { $acquired = $true }
    if (!$acquired) { throw 'Another switch is already in progress.' }
    Confirm-PreviewIdle
    $before = Read-PreviewPackage $From
    $after = Read-PreviewPackage $To
    $changes = foreach ($file in $files) {
        $current = Get-PreviewHash $file
        if ($current -ne $before[$file].Hash -and !($Resume -and $current -eq $after[$file].Hash)) {
            throw "Unrecognized installation file $file. No files were switched."
        }
        if ($current -ne $after[$file].Hash) { $file }
    }
    if (!$PSCmdlet.ShouldProcess($root, "Switch $From to $To")) { return }
    $done = [Collections.Generic.Stack[string]]::new()
    try {
        foreach ($file in $changes) {
            Set-PreviewFile $file $before[$file] $after[$file]
            $done.Push($file)
        }
        foreach ($file in $files) {
            if ((Get-PreviewHash $file) -ne $after[$file].Hash) { throw "Verification failed at $file." }
        }
        "Verified $To ($($files.Count) files, $($done.Count) replaced)."
        'If the unpacked Chrome extension is enabled, reload it in chrome://extensions before reconnecting.'
    } catch {
        $failed = $_
        while ($done.Count) {
            $file = $done.Pop()
            try { Set-PreviewFile $file $after[$file] $before[$file] }
            catch { Write-Warning "Could not restore $file. Close the application and retry with -Resume." }
        }
        Write-Warning "Verify before launch. To finish use -From $From -To $To -Resume. To restore use -From $To -To $From -Resume."
        throw $failed
    }
} finally {
    if ($acquired) { $lock.ReleaseMutex() }
    $lock.Dispose()
}
