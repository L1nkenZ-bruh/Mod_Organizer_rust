<#
.SYNOPSIS
    Copy profile text files and a sample of meta.ini files into fixtures/.

.DESCRIPTION
    The number of mods is read from the instance at runtime. The script picks
    meta.ini samples evenly across the sorted mod list, so it stays useful for
    any mod pack size.

.EXAMPLE
    .\collect-fixtures.ps1
    .\collect-fixtures.ps1 -Instance 'E:\MO2' -Profile 'Default' -MetaSamples 50
#>
[CmdletBinding()]
param(
    [string]$Instance = 'E:\MO2',
    [string]$Profile = '',
    [int]$MetaSamples = 30,
    [string]$OutDir
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path -LiteralPath $Instance)) {
    throw "Instance not found: $Instance"
}
if (-not $OutDir) {
    $OutDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'fixtures'
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$profileRoot = Join-Path $Instance 'profiles'
if (-not (Test-Path -LiteralPath $profileRoot)) {
    throw "No profiles directory: $profileRoot"
}

if (-not $Profile) {
    $ini = Join-Path $Instance 'ModOrganizer.ini'
    if (Test-Path -LiteralPath $ini) {
        $line = Select-String -Path $ini -Pattern '^selected_profile=' | Select-Object -First 1
        if ($line) {
            $raw = $line.Line.Substring('selected_profile='.Length)
            if ($raw -match '^@ByteArray\((.*)\)$') {
                $Profile = $Matches[1]
            } elseif ($raw -match '^"(.*)"$') {
                $Profile = $Matches[1]
            } else {
                $Profile = $raw
            }
        }
    }
}
if (-not $Profile) {
    $first = Get-ChildItem -LiteralPath $profileRoot -Directory | Select-Object -First 1
    if (-not $first) {
        throw "No profiles found in $profileRoot"
    }
    $Profile = $first.Name
}

$profileDir = Join-Path $profileRoot $Profile
if (-not (Test-Path -LiteralPath $profileDir)) {
    throw "Profile not found: $profileDir"
}

$textFiles = @(
    'modlist.txt',
    'plugins.txt',
    'loadorder.txt',
    'lockedorder.txt',
    'archives.txt',
    'settings.ini',
    'initweaks.ini',
    'skyrim.ini',
    'skyrimprefs.ini',
    'skyrimcustom.ini'
)

$copied = @()
foreach ($name in $textFiles) {
    $source = Join-Path $profileDir $name
    if (Test-Path -LiteralPath $source) {
        Copy-Item -LiteralPath $source -Destination (Join-Path $OutDir $name) -Force
        $copied += $name
    }
}

$modlistPath = Join-Path $profileDir 'modlist.txt'
$pluginsPath = Join-Path $profileDir 'plugins.txt'
$loadorderPath = Join-Path $profileDir 'loadorder.txt'

$modLines = @()
if (Test-Path -LiteralPath $modlistPath) {
    $modLines = @(Get-Content -LiteralPath $modlistPath | Where-Object { $_ -and -not $_.StartsWith('#') })
}
$pluginLines = @()
if (Test-Path -LiteralPath $pluginsPath) {
    $pluginLines = @(Get-Content -LiteralPath $pluginsPath | Where-Object { $_ -and -not $_.StartsWith('#') })
}
$loadorderLines = @()
if (Test-Path -LiteralPath $loadorderPath) {
    $loadorderLines = @(Get-Content -LiteralPath $loadorderPath | Where-Object { $_ -and -not $_.StartsWith('#') })
}

$summary = [ordered]@{
    collected_at      = (Get-Date).ToString('o')
    instance          = $Instance
    profile           = $Profile
    profile_dir       = $profileDir
    copied_files      = $copied
    mods_total        = $modLines.Count
    mods_enabled      = @($modLines | Where-Object { $_ -match '^\+' }).Count
    mods_disabled     = @($modLines | Where-Object { $_ -match '^-' }).Count
    mods_foreign      = @($modLines | Where-Object { $_ -match '^\*' }).Count
    plugins_total     = $pluginLines.Count
    plugins_active    = @($pluginLines | Where-Object { $_ -match '^\*' }).Count
    loadorder_total   = $loadorderLines.Count
    meta_samples      = 0
}

$modsDir = Join-Path $Instance 'mods'
if ((Test-Path -LiteralPath $modsDir) -and $MetaSamples -gt 0) {
    $modDirs = @(
        Get-ChildItem -LiteralPath $modsDir -Directory |
            Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'meta.ini') } |
            Sort-Object Name
    )

    if ($modDirs.Count -gt 0) {
        $take = [Math]::Min($MetaSamples, $modDirs.Count)
        $step = [Math]::Max(1, [Math]::Floor($modDirs.Count / $take))
        $picked = @()
        for ($i = 0; $i -lt $modDirs.Count -and $picked.Count -lt $take; $i += $step) {
            $picked += $modDirs[$i]
        }

        $metaOut = Join-Path $OutDir 'meta'
        New-Item -ItemType Directory -Force -Path $metaOut | Out-Null

        $index = 0
        foreach ($mod in $picked) {
            $index++
            $safe = ($mod.Name -replace '[^\w\.\- ]', '_')
            if ($safe.Length -gt 80) {
                $safe = $safe.Substring(0, 80)
            }
            $dest = Join-Path $metaOut ("{0:D4}-{1}" -f $index, $safe)
            New-Item -ItemType Directory -Force -Path $dest | Out-Null
            Copy-Item -LiteralPath (Join-Path $mod.FullName 'meta.ini') -Destination (Join-Path $dest 'meta.ini') -Force
        }

        $summary.meta_samples = $picked.Count
    }
}

$summaryPath = Join-Path $OutDir 'summary.json'
$summary | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $summaryPath -Encoding UTF8

Write-Host ("Instance: {0}" -f $Instance)
Write-Host ("Profile:  {0}" -f $Profile)
Write-Host ("Mods:     {0} total, {1} enabled, {2} disabled, {3} foreign" -f $summary.mods_total, $summary.mods_enabled, $summary.mods_disabled, $summary.mods_foreign)
Write-Host ("Plugins:  {0} total, {1} active" -f $summary.plugins_total, $summary.plugins_active)
Write-Host ("Meta samples: {0}" -f $summary.meta_samples)
Write-Host ("Fixtures: {0}" -f $OutDir)
Write-Host ("Summary:  {0}" -f $summaryPath)
