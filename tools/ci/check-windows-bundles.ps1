$ErrorActionPreference = 'Stop'
$bundle = Join-Path $PSScriptRoot '../../target/debug/bundle'

function Get-SinglePackage([string]$pattern) {
    $items = @(Get-ChildItem -Path (Join-Path $bundle $pattern) -File)
    if ($items.Count -ne 1) { throw "Expected one $pattern, found $($items.Count)" }
    return $items[0].FullName
}

function Assert-Payload([string]$package, [string[]]$files) {
    Write-Host "$package contains $($files -join ', ')"
    foreach ($name in 'openply-app.exe', 'LICENSE', 'THIRD_PARTY_NOTICES.md') {
        if ($name -notin $files) { throw "$package is missing $name" }
    }
}

$nsis = Get-SinglePackage 'nsis/*.exe'
$listing = & 7z l -slt -ba $nsis
if ($LASTEXITCODE -ne 0) { throw "Cannot list $nsis" }
$files = foreach ($line in $listing) {
    if ($line -match '^Path = (.+)$') { Split-Path -Leaf $Matches[1] }
}
Assert-Payload $nsis $files

# Read the MSI File table in read-only mode. Long names follow the optional DOS alias.
$msi = Get-SinglePackage 'msi/*.msi'
$installer = New-Object -ComObject WindowsInstaller.Installer
$db = $installer.OpenDatabase($msi, 0)
$view = $db.OpenView('SELECT `FileName` FROM `File`')
$view.Execute()
$files = while ($record = $view.Fetch()) { ($record.StringData(1) -split '\|')[-1] }
Assert-Payload $msi $files
