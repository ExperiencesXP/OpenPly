# Windows release benchmark. Pass the openply_insights-*.exe test binaries printed by
# cargo test --locked --release -p openply-insights --lib --no-run
# for the benchmark-only commit and the current branch. Keep each in its own target
# directory if rebuilding would overwrite a binary.
param(
    [Parameter(Mandatory)][string]$Before,
    [Parameter(Mandatory)][string]$After,
    [ValidateRange(1, 50)][int]$Rounds = 3
)
$ErrorActionPreference = 'Stop'
$previousDir = $env:OPENPLY_DATA_DIR
$previousMode = $env:INSIGHTS_BENCH
$dir = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString()))
$env:OPENPLY_DATA_DIR = $dir.FullName

function Measure-InsightsReport([string]$Binary, [string]$Label) {
    $out = Join-Path $dir.FullName "$Label.log"
    $err = Join-Path $dir.FullName "$Label.err"
    $process = Start-Process -FilePath $Binary -WindowStyle Hidden -PassThru `
        -ArgumentList 'benchmark::start', '--ignored', '--nocapture' `
        -RedirectStandardOutput $out -RedirectStandardError $err
    $peak = 0L
    while (!$process.HasExited) {
        $process.Refresh()
        $peak = [Math]::Max($peak, $process.PeakWorkingSet64)
        Start-Sleep -Milliseconds 50
    }
    $process.WaitForExit()
    "$Label peak working set $peak bytes"
    Get-Content -LiteralPath $out, $err
    if ($process.ExitCode -ne 0 -or !(Select-String -Quiet -SimpleMatch '1 passed' -LiteralPath $out)) {
        throw "$Label failed"
    }
}

try {
    "Synthetic archive and logs in $($dir.FullName)"
    $env:INSIGHTS_BENCH = 'generate'
    Measure-InsightsReport $After 'generate'
    Remove-Item Env:INSIGHTS_BENCH
    $sidecar = Join-Path $dir.FullName 'insights-benchmark.sqlite.insights-cache'
    foreach ($round in 1..$Rounds) {
        Measure-InsightsReport $Before "before-$round"
        if (Test-Path -LiteralPath $sidecar) { Remove-Item -LiteralPath $sidecar }
        Measure-InsightsReport $After "cold-$round"
        Measure-InsightsReport $After "restart-$round"
    }
} finally {
    $env:OPENPLY_DATA_DIR = $previousDir
    $env:INSIGHTS_BENCH = $previousMode
}
