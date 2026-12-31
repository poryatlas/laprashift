#requires -Version 7.3
# Run after the Vite and cargo build --release --locked --features custom-protocol --bins steps.
# Only build local, unsigned release candidates. Never overwrite a previous archive.
[CmdletBinding()]
param([string] $ArchiveDirectory = (Join-Path $PSScriptRoot '..\target\preview'))
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Run the checks and package on Windows.' }
$repo = Split-Path $PSScriptRoot
$desktop = Join-Path $repo 'apps\desktop'
$release = Join-Path $repo 'target\release'
$version = (Get-Content -LiteralPath "$desktop\package.json" -Raw | ConvertFrom-Json).version
if ($version -cnotmatch '^0\.4\.0-rc\.([1-9][0-9]{0,4})\z' -or [int]$Matches[1] -gt 65524) {
    throw 'Expected a 0.4 release candidate.'
}
# Chrome revisions 1-10 belong to previews, 65535 to the stable release.
$chromeVersion = "0.4.0.$(10 + [int]$Matches[1])"
$extension = Join-Path $repo 'apps\chrome-extension'
$manifest = Get-Content -LiteralPath "$extension\manifest.json" -Raw | ConvertFrom-Json
if ($manifest.version_name -cne $version -or $manifest.version -cne $chromeVersion) {
    throw 'Chrome extension version mismatch.'
}
$js = @(Get-ChildItem -LiteralPath "$desktop\dist\assets" -Filter 'index-*.js' -File)
if ($js.Count -ne 1) { throw 'Expected one compiled entry.' }
$bundle = [IO.File]::ReadAllText($js[0].FullName)
$stamp = [regex]::Matches($bundle, '\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z')
if (!$bundle.Contains($version) -or $stamp.Count -ne 1) { throw 'Rebuild the desktop bundle.' }
foreach ($exe in 'laprashift.exe','laprashift-chrome.exe') {
    $file = Get-Item -LiteralPath "$release\$exe"
    if ($file.VersionInfo.ProductVersion -cne $version -or $file.LastWriteTimeUtc -lt $js[0].LastWriteTimeUtc) {
        throw "Rebuild $exe after compiling the frontend."
    }
}
$name = "LapraShift-$version"
$base = "$name-windows-x64"
$sums = "$name-SHA256SUMS.txt"
# Resolve against the caller's PowerShell location before passing paths to .NET and Node.
$provider = $drive = $null
$ArchiveDirectory = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath(
    $ArchiveDirectory, [ref]$provider, [ref]$drive)
if ($provider.Name -ne 'FileSystem') { throw 'Expected a filesystem archive directory.' }
$outputs = $base, "$base.zip", $sums
foreach ($leaf in $outputs) {
    $path = Join-Path $ArchiveDirectory $leaf
    if (Test-Path -LiteralPath $path) { throw "Archive output already exists for $leaf." }
}

$stageName = ".laprashift-$([guid]::NewGuid().ToString('N'))"
$stage = (New-Item -Path (Join-Path $ArchiveDirectory $stageName) -ItemType Directory).FullName
try {
    $root = Join-Path $stage $base
    $list = Join-Path $stage $sums
    $null = New-Item -Path "$root\chrome-extension" -ItemType Directory
    Copy-Item -LiteralPath "$release\laprashift.exe" -Destination "$root\LapraShift.exe"
    Copy-Item -LiteralPath "$release\laprashift-chrome.exe","$release\WebView2Loader.dll","$desktop\src-tauri\laprashift-chrome.json" -Destination $root
    foreach ($file in 'background.js','bridge.mjs','manifest.json','popup.css','popup.html','popup.js','profile.mjs','protection.mjs','recovery.mjs') {
        Copy-Item -LiteralPath "$extension\$file" -Destination "$root\chrome-extension"
    }
    Copy-Item -LiteralPath "$repo\docs\windows-preview.md" -Destination "$root\使用说明.txt"
    Copy-Item -LiteralPath "$repo\docs\progress.md" -Destination "$root\进展摘要.md"
    Set-Content -LiteralPath "$root\VERSION.txt" -Encoding utf8NoBOM -Value @(
        "LapraShift $version", 'Windows x64 portable release candidate (unsigned)',
        "Desktop bundle $($stamp[0].Value). Local validation only. Not for public distribution."
    )
    # Node error stacks can include local source and staging paths.
    foreach ($mode in '--write','--check') {
        node "$PSScriptRoot\windows-notices.mjs" $mode $root 2>$null
        if ($LASTEXITCODE) { throw "License check failed ($mode, exit $LASTEXITCODE)." }
    }
    node "$PSScriptRoot\check-windows-icons.mjs" $root 2>$null
    if ($LASTEXITCODE) { throw "Icon check failed (exit $LASTEXITCODE)." }
    $files = @(Get-ChildItem -LiteralPath $root -File -Recurse)
    if ($files.Count -ne 22) { throw 'Unexpected portable file count.' }
    [IO.Compression.ZipFile]::CreateFromDirectory($root, "$root.zip", 'Optimal', $true)
    $zip = [IO.Compression.ZipFile]::OpenRead("$root.zip")
    try {
        if ($zip.Entries.Count -ne $files.Count) { throw 'Unexpected ZIP layout.' }
        foreach ($file in $files) {
            $relative = [IO.Path]::GetRelativePath($root, $file.FullName).Replace('\','/')
            $stream = $zip.GetEntry("$base/$relative").Open()
            try { $digest = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash }
            finally { $stream.Dispose() }
            if ($digest -ne (Get-FileHash -LiteralPath $file.FullName).Hash) { throw "Bad archived file $relative." }
        }
    } finally { $zip.Dispose() }
    $hash = (Get-FileHash -LiteralPath "$root.zip").Hash.ToLowerInvariant()
    $record = "$hash  $base.zip"
    Set-Content -LiteralPath $list -Encoding ascii -Value $record

    # MoveTo refuses concurrent collisions. Publish the checksum last.
    $published = @()
    try {
        foreach ($leaf in $outputs) {
            $item = Get-Item -LiteralPath (Join-Path $stage $leaf)
            $item.MoveTo((Join-Path $ArchiveDirectory $leaf))
            $published += $item
        }
    } catch {
        foreach ($item in $published) { $item.MoveTo((Join-Path $stage $item.Name)) }
        throw 'Archive publication failed. Check for existing files or locked outputs.'
    }
} finally {
    $folder = Get-Item -LiteralPath $stage -Force
    if ($folder.Name -cne $stageName -or $folder.Parent.FullName -ne [IO.Path]::TrimEndingDirectorySeparator($ArchiveDirectory) -or
        $folder.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)) { throw 'Unexpected staging folder.' }
    Remove-Item -LiteralPath $folder.FullName -Recurse -Force
}
$record
