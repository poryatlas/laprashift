# Only for a fresh soak fixture. Never read or change the installed host.
param(
    [Parameter(Mandatory)][ValidateSet('add','remove')] [string] $Action,
    [Parameter(Mandatory)] [string] $Folder,
    [Parameter(Mandatory)][ValidatePattern('^io\.github\.poryatlas\.laprashift\.qa_[a-f0-9]{32}$')] [string] $Name
)
$ErrorActionPreference = 'Stop'
$folderInfo=Get-Item -LiteralPath $Folder
$parent=(Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName.TrimEnd('\')
if($folderInfo.Parent.FullName -ne $parent -or $folderInfo.Name -notmatch '^LapraShift-soak-[a-zA-Z0-9]{6}$' -or
   $folderInfo.Attributes.HasFlag([IO.FileAttributes]::ReparsePoint)){throw 'Unexpected test folder'}
$path=Join-Path $folderInfo.FullName 'host.json'
$config=Get-Content -Raw -LiteralPath $path | ConvertFrom-Json
if($config.name -cne $Name -or $config.path -cne 'laprashift-chrome.exe' -or
   $config.allowed_origins.Count -ne 1 -or $config.allowed_origins[0] -cne 'chrome-extension://jldompnopfdbbabpbapnhgcdhlmhnemb/'){
    throw 'Unexpected native messaging manifest'
}
$registry=[Microsoft.Win32.Registry]::CurrentUser
$key='Software\Google\Chrome\NativeMessagingHosts\'+$Name
$entry=$registry.OpenSubKey($key)
if($Action -eq 'add'){
    if($entry){$entry.Dispose(); throw 'Host already exists'}
    $entry=$registry.CreateSubKey($key)
    try { $entry.SetValue('', $path, [Microsoft.Win32.RegistryValueKind]::String) }
    finally { $entry.Dispose() }
} elseif($entry) {
    try {
        if($entry.GetValue('') -cne $path -or $entry.ValueCount -ne 1 -or $entry.SubKeyCount -ne 0){
            throw 'Refusing to remove changed registration'
        }
    } finally { $entry.Dispose() }
    $registry.DeleteSubKey($key)
    if($registry.OpenSubKey($key)){throw 'Temporary registration remains'}
}
