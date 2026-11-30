<#
.SYNOPSIS
    Sample memory usage of a running Mod Organizer 2 process.

.DESCRIPTION
    Works with any instance and any number of mods: it only looks at the
    process, never at the mod list. Run it once per scenario (idle, refresh,
    browser open, game running) and keep the CSV files as the baseline.

.EXAMPLE
    .\measure-mo2.ps1 -Label idle -Seconds 60
    .\measure-mo2.ps1 -Label refresh -Seconds 120 -IntervalMs 200
#>
[CmdletBinding()]
param(
    [string]$ProcessName = 'ModOrganizer',
    [string]$Label = 'idle',
    [int]$Seconds = 60,
    [int]$IntervalMs = 1000,
    [string]$OutDir
)

$ErrorActionPreference = 'Stop'

if (-not $OutDir) {
    $OutDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'measurements'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$candidates = @(Get-Process -Name $ProcessName -ErrorAction SilentlyContinue)
if ($candidates.Count -eq 0) {
    throw "Process '$ProcessName' is not running. Start MO2 first."
}

# If several instances are running, measure the largest one.
$proc = $candidates | Sort-Object -Property WorkingSet64 -Descending | Select-Object -First 1

Write-Host ("Measuring PID {0} ({1}) for {2}s, label '{3}'" -f $proc.Id, $proc.ProcessName, $Seconds, $Label)

$samples = [System.Collections.Generic.List[object]]::new()
$deadline = (Get-Date).AddSeconds([Math]::Max(1, $Seconds))

while ((Get-Date) -lt $deadline) {
    $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
    if (-not $p) {
        Write-Warning "Process exited during measurement."
        break
    }

    $samples.Add([pscustomobject]@{
        Label     = $Label
        Timestamp = (Get-Date).ToString('o')
        PrivateMB = [Math]::Round($p.PrivateMemorySize64 / 1MB, 1)
        WorkingMB = [Math]::Round($p.WorkingSet64 / 1MB, 1)
        PeakMB    = [Math]::Round($p.PeakWorkingSet64 / 1MB, 1)
        Threads   = $p.Threads.Count
        Handles   = $p.HandleCount
    })

    Start-Sleep -Milliseconds ([Math]::Max(50, $IntervalMs))
}

if ($samples.Count -eq 0) {
    throw "No samples were collected."
}

$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$csvPath = Join-Path $OutDir ("mo2-{0}-{1}.csv" -f $Label, $stamp)
$samples | Export-Csv -NoTypeInformation -Encoding UTF8 -Path $csvPath

$private = $samples | Measure-Object -Property PrivateMB -Average -Minimum -Maximum
$working = $samples | Measure-Object -Property WorkingMB -Average -Minimum -Maximum
$peak = ($samples | Measure-Object -Property PeakMB -Maximum).Maximum
$threads = ($samples | Measure-Object -Property Threads -Maximum).Maximum
$handles = ($samples | Measure-Object -Property Handles -Maximum).Maximum

Write-Host ""
Write-Host ("Samples: {0}" -f $samples.Count)
Write-Host ("Private MB: min {0}, avg {1}, max {2}" -f $private.Minimum, [Math]::Round($private.Average, 1), $private.Maximum)
Write-Host ("Working MB: min {0}, avg {1}, max {2}" -f $working.Minimum, [Math]::Round($working.Average, 1), $working.Maximum)
Write-Host ("Peak working MB: {0}" -f $peak)
Write-Host ("Max threads: {0}, max handles: {1}" -f $threads, $handles)
Write-Host ("CSV: {0}" -f $csvPath)
