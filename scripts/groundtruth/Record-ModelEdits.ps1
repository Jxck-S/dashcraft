<#
.SYNOPSIS
Records whether Power BI Desktop's engine accepts model edits (the "model-edits" corpus; ADR-0011).

.DESCRIPTION
For each corpus with "language": "edit" (reference/groundtruth/corpus/model-edits.json) this
script finds the running Desktop model that has the corpus's tables (open the fixture in Desktop
first, reference/groundtruth/README.md), makes each case's edit on it with Microsoft's Tabular
Object Model (NuGet Microsoft.AnalysisServices, downloaded once into target/groundtruth/tools/tom,
never committed), saves it to the engine (Model.SaveChanges) and records the verdict: "ok" when
the engine accepts it (the edit is then removed again, so the model ends as it started) or
"refused" with the engine's message. Only the documented TOM API and the engine's messages are
used. Writes reference/groundtruth/recordings/<suite>.json. Windows only, PowerShell 7.

A case's query holds `key: value` lines; the edits are:
  edit: createRelationship   fromColumn: Table.Column, toColumn: Table.Column, isActive: true|false

.EXAMPLE
pwsh scripts/groundtruth/Record-ModelEdits.ps1
#>
[CmdletBinding()]
param(
    [string[]]$Corpus,
    [int]$Port,
    [string]$OutDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'GroundTruth.psm1') -Force

$TomVersion = '19.118.3'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$tools = Join-Path $root 'target\groundtruth\tools'
$lib = Join-Path $tools 'tom\lib\net8.0'
if (-not (Test-Path (Join-Path $lib 'Microsoft.AnalysisServices.Tabular.dll'))) {
    New-Item -ItemType Directory -Force $tools | Out-Null
    $zip = Join-Path $tools 'tom.zip'
    Invoke-WebRequest "https://api.nuget.org/v3-flatcontainer/microsoft.analysisservices/$TomVersion/microsoft.analysisservices.$TomVersion.nupkg" -OutFile $zip
    Expand-Archive -Force $zip (Join-Path $tools 'tom')
}
if (-not ('Microsoft.AnalysisServices.Tabular.Server' -as [type])) {
    foreach ($n in 'Runtime.Core', 'Runtime.Windows', 'Core', 'Tabular.Json', 'Tabular') {
        Add-Type -Path (Join-Path $lib "Microsoft.AnalysisServices.$n.dll") | Out-Null
    }
}

if (-not $Corpus) {
    $Corpus = Get-ChildItem (Join-Path $root 'reference\groundtruth\corpus') -Filter *.json | ForEach-Object FullName
}
$Corpus = @($Corpus | ForEach-Object { $_ -split ',' } | Where-Object { $_ } | ForEach-Object { (Resolve-Path $_).Path })
if (-not $OutDir) { $OutDir = Join-Path $root 'reference\groundtruth\recordings' }
New-Item -ItemType Directory -Force $OutDir | Out-Null
$desktopVersion = Get-GtDesktopVersion

function Connect-GtModel([string[]]$RequiredTables) {
    $ports = if ($Port) { @($Port) } else { @(Get-GtInstances | ForEach-Object Port) }
    $found = @()
    foreach ($p in $ports) {
        $s = [Microsoft.AnalysisServices.Tabular.Server]::new()
        try { $s.Connect("Data Source=localhost:$p") } catch { continue }
        # An engine without a model (an "Untitled" window or one whose file failed to load) has no database.
        $db = if ($s.Databases.Count -gt 0) { $s.Databases[0] } else { $null }
        if ($db -and @($RequiredTables | Where-Object { -not $db.Model.Tables.Contains($_) }).Count -eq 0) {
            $found += $s
        } else { $s.Disconnect() }
    }
    if ($found.Count -eq 0) { throw "No running Power BI Desktop model has the tables: $($RequiredTables -join ', '). Open the fixture in Desktop first." }
    if ($found.Count -gt 1) {
        $found | ForEach-Object { $_.Disconnect() }
        throw 'Several open Desktop models match; close the others or pass -Port.'
    }
    return $found[0]
}

function Get-GtColumn($Model, [string]$Ref) {
    $table, $column = $Ref -split '\.', 2
    return $Model.Tables[$table].Columns[$column]
}

function Invoke-GtEdit($Model, $Spec) {
    <# Makes the edit, saves it and returns $null (accepted, then undone) or the engine's message. #>
    $name = 'DashCraft ground-truth probe'
    switch ($Spec.edit) {
        'createRelationship' {
            $r = [Microsoft.AnalysisServices.Tabular.SingleColumnRelationship]::new()
            $r.Name = $name
            $r.FromColumn = Get-GtColumn $Model $Spec.fromColumn
            $r.ToColumn = Get-GtColumn $Model $Spec.toColumn
            $r.IsActive = $Spec.isActive -eq 'true'
            $Model.Relationships.Add($r)
            try {
                $null = $Model.SaveChanges()
            } catch {
                $e = $_.Exception
                while ($e.InnerException) { $e = $e.InnerException }
                $Model.UndoLocalChanges()
                $msg = [string]$e.Message
                if ($msg -match "(?s)Error returned: '(.*?)\s*'\.?\s*$") { $msg = $Matches[1] }
                return $msg.Trim()
            }
            $null = $Model.Relationships.Remove($name)
            $null = $Model.SaveChanges()
            return $null
        }
        default { throw "unknown edit '$($Spec.edit)'" }
    }
}

foreach ($file in $Corpus) {
    $suite = Get-Content -Raw $file | ConvertFrom-Json -NoEnumerate
    if (-not ($suite.PSObject.Properties['language'] -and $suite.language -eq 'edit')) { continue }
    $server = Connect-GtModel -RequiredTables $suite.requiresTables
    $out = [System.Text.StringBuilder]::new()
    try {
        $model = $server.Databases[0].Model
        [void]$out.Append("{`n")
        [void]$out.Append('  "schemaVersion": 1,' + "`n")
        [void]$out.Append('  "suite": ' + (ConvertTo-GtJsonString $suite.suite) + ",`n")
        [void]$out.Append('  "desktop": { "version": ' + (ConvertTo-GtJsonString $desktopVersion) + ', "engine": ' + (ConvertTo-GtJsonString ([string]$server.Version)) + ' },' + "`n")
        [void]$out.Append('  "oracle": { "name": "Microsoft.AnalysisServices (TOM) against Power BI Desktop''s engine", "version": ' + (ConvertTo-GtJsonString $TomVersion) + ' },' + "`n")
        [void]$out.Append('  "recordedOn": "' + (Get-Date -Format 'yyyy-MM-dd') + '",' + "`n")
        [void]$out.Append('  "cases": [')
        $first = $true
        $refused = 0
        foreach ($case in $suite.cases) {
            $spec = @{}
            foreach ($line in ([string]$case.query -split "`n")) {
                if ($line -match '^([A-Za-z]+): (.*)$') { $spec[$Matches[1]] = $Matches[2] }
            }
            $err = Invoke-GtEdit $model ([pscustomobject]$spec)
            [void]$out.Append($(if ($first) { "`n" } else { ",`n" }))
            $first = $false
            [void]$out.Append('    {' + "`n")
            [void]$out.Append('      "id": ' + (ConvertTo-GtJsonString $case.id) + ",`n")
            [void]$out.Append('      "query": ' + (ConvertTo-GtJsonString $case.query) + ",`n")
            if ($null -eq $err) {
                [void]$out.Append('      "verdict": "ok"' + "`n")
            } else {
                $refused++
                [void]$out.Append('      "verdict": "refused",' + "`n")
                [void]$out.Append('      "error": ' + (ConvertTo-GtJsonString $err) + "`n")
            }
            [void]$out.Append('    }')
        }
        [void]$out.Append("`n  ]`n}`n")
    } finally { $server.Disconnect() }
    $path = Join-Path $OutDir "$($suite.suite).json"
    [IO.File]::WriteAllText($path, $out.ToString(), [Text.UTF8Encoding]::new($false))
    Write-Host ("{0}: {1} cases ({2} refused) -> {3}" -f $suite.suite, $suite.cases.Count, $refused, $path)
}
