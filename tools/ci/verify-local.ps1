# Use the same gates and exit status as Bash, including npm run smoke after the UI build.
$ErrorActionPreference = 'Stop'
$bash = 'bash'
if ($env:OS -eq 'Windows_NT') {
    # Prefer Git for Windows over the WSL launcher in System32.
    $gitDir = Split-Path (Get-Command git.exe).Source
    $gitBash = Join-Path $gitDir '..\bin\bash.exe'
    if (Test-Path -LiteralPath $gitBash) { $bash = $gitBash }
}
$scriptPath = Join-Path $PSScriptRoot 'verify-local.sh'
& $bash $scriptPath.Replace('\', '/') @args
exit $LASTEXITCODE
