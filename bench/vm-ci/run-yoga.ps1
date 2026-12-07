param(
    [Parameter(Mandatory)][string]$ArtifactDir,
    [Parameter(Mandatory)][string]$OutputDir,
    [Parameter(Mandatory)][string]$ExpectedCommit,
    [string]$HarnessDir = 'C:\Users\Public\enquadre-bench-ci'
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$timings = [ordered]@{
    stage_start = [DateTime]::UtcNow.ToString('o')
}

$expectedHarness = @{
    'capture-latency.exe'         = '523eae896d097f092332307770a312e5bf4beb817a7c00cd5c97bc9b3f2bac2f'
    'console-guard.exe'           = '791f732fd6a963aadf2c271c83d7bbc4ac5c9fab7620a1e2d1d3dcb15dc48cae'
    'editor-fixture.exe'          = '816e8195ea63a2258926f18de197ee7d54e0eba9e3715af33c29258b92ab17f7'
    'editor-process-observer.exe' = '29f57ff7f9c772741907ef24dff93705a4601e35b3b7428f83ec99ca7edb2f78'
    'recover-desktop.exe'         = 'dff185d80675da087332b606e3e6f727b7b5f4bde3a9b1a997555808e5704d93'
    'yoga-display-audit.exe'      = 'f50eade7f7443588116bc5cf9fc9eaa26b59e7e627b1155d5d4a73952efaf6ea'
}

foreach ($name in $expectedHarness.Keys) {
    $file = Join-Path $HarnessDir $name
    if (!(Test-Path -LiteralPath $file)) { throw "Missing pinned Yoga harness binary: $file" }
    $hash = (Get-FileHash -LiteralPath $file).Hash.ToLower()
    if ($hash -ne $expectedHarness[$name]) {
        throw "Harness hash mismatch for ${name}: expected $($expectedHarness[$name]), got $hash"
    }
}

$meta = Get-Content -LiteralPath (Join-Path $ArtifactDir 'metadata.json') | ConvertFrom-Json
if ($meta.commit -ne $ExpectedCommit) {
    throw "Artifact commit $($meta.commit) does not match expected commit $ExpectedCommit"
}

$setupPath = (Resolve-Path (Join-Path $ArtifactDir $meta.package_file)).Path
$exeSource = (Resolve-Path (Join-Path $ArtifactDir 'Enquadre.exe')).Path
$inventoryPath = (Resolve-Path (Join-Path $ArtifactDir 'installed-inventory.json')).Path

if ((Get-FileHash -LiteralPath $setupPath).Hash.ToLower() -ne $meta.package_sha256.ToLower()) {
    throw 'Downloaded Windows installer SHA-256 mismatch'
}
if ((Get-FileHash -LiteralPath $exeSource).Hash.ToLower() -ne $meta.exe_sha256.ToLower()) {
    throw 'Downloaded Windows executable SHA-256 mismatch'
}

New-Item -ItemType Directory -Force $OutputDir | Out-Null
$runId = [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss') + '-' + ([guid]::NewGuid().ToString('N').Substring(0, 8))
$stage = Join-Path 'C:\Users\Public' "enquadre-ci-yoga-$runId"
$appDir = Join-Path $stage 'app'
New-Item -ItemType Directory -Force $appDir | Out-Null

foreach ($name in @($expectedHarness.Keys + @('display-pin.tsv'))) {
    Copy-Item -LiteralPath (Join-Path $HarnessDir $name) -Destination (Join-Path $stage $name) -Force
}
Copy-Item -LiteralPath $exeSource -Destination (Join-Path $appDir 'Enquadre.exe') -Force
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'windows.ps1') -Destination (Join-Path $stage 'windows.ps1') -Force

$fixtureScript = @'
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
try {
    & powershell.exe -NoProfile -NonInteractive -File "$PSScriptRoot/windows.ps1" -Root $PSScriptRoot -Output "$PSScriptRoot/run-01"
    if ($LASTEXITCODE) { throw "Windows benchmark exited $LASTEXITCODE" }
} catch {
    $_ | Out-String | Set-Content "$PSScriptRoot/run-01-error.txt"
    exit 1
}
'@
Set-Content -LiteralPath (Join-Path $stage 'fixture.ps1') -Value $fixtureScript

$trialTask = 'EnquadreYogaCIBench'
$recoverTask = 'EnquadreYogaCIRecovery'
if (Get-ScheduledTask -TaskName $trialTask, $recoverTask -ErrorAction SilentlyContinue) {
    throw 'Previous Yoga CI benchmark task is still registered'
}

$principal = New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive -RunLevel Limited
$trialAction = New-ScheduledTaskAction -Execute (Join-Path $stage 'console-guard.exe') -Argument 'trial' -WorkingDirectory $stage
$restoreCmd = 'Start-Transcript "{0}\restore.txt"; & "{0}\recover-desktop.exe" restore; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; & "{0}\recover-desktop.exe" audit; exit $LASTEXITCODE' -f $stage
$restoreEncoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($restoreCmd))
$restoreAction = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand $restoreEncoded"
$trigger = New-ScheduledTaskTrigger -Once -At (Get-Date).AddMinutes(22)
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit (New-TimeSpan -Minutes 22) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries

Register-ScheduledTask -TaskName $recoverTask -Action $restoreAction -Principal $principal -Trigger $trigger -Settings $settings | Out-Null
Register-ScheduledTask -TaskName $trialTask -Action $trialAction -Principal $principal -Settings $settings | Out-Null

function Wait-Task([string]$Name) {
    Start-Sleep 2
    $until = (Get-Date).AddMinutes(21)
    while ((Get-ScheduledTask -TaskName $Name).State -eq 'Running' -and (Get-Date) -lt $until) {
        Start-Sleep 1
    }
    if ((Get-ScheduledTask -TaskName $Name).State -eq 'Running') {
        throw "$Name exceeded timeout"
    }
    return (Get-ScheduledTaskInfo -TaskName $Name).LastTaskResult
}

$timings.bench_start = [DateTime]::UtcNow.ToString('o')
$trialExit = -1
try {
    Start-ScheduledTask -TaskName $trialTask
    $trialExit = Wait-Task $trialTask
    Write-Host "Yoga trial exit code: $trialExit"
} finally {
    $timings.bench_end = [DateTime]::UtcNow.ToString('o')
    if ((Get-ScheduledTask -TaskName $trialTask -ErrorAction SilentlyContinue).State -eq 'Running') {
        Stop-ScheduledTask -TaskName $trialTask -ErrorAction SilentlyContinue
        $stopBy = (Get-Date).AddSeconds(15)
        while ((Get-ScheduledTask -TaskName $trialTask -ErrorAction SilentlyContinue).State -eq 'Running' -and (Get-Date) -lt $stopBy) {
            Start-Sleep 1
        }
    }
    Unregister-ScheduledTask -TaskName $trialTask -Confirm:$false -ErrorAction SilentlyContinue
    $recoverExit = -1
    try {
        Start-ScheduledTask -TaskName $recoverTask -ErrorAction SilentlyContinue
        $recoverExit = Wait-Task $recoverTask
    } finally {
        if ((Get-ScheduledTask -TaskName $recoverTask -ErrorAction SilentlyContinue).State -eq 'Running') {
            Stop-ScheduledTask -TaskName $recoverTask -ErrorAction SilentlyContinue
        }
        Unregister-ScheduledTask -TaskName $recoverTask -Confirm:$false -ErrorAction SilentlyContinue
    }
    if (Test-Path -LiteralPath (Join-Path $stage 'run-01')) {
        if (Test-Path -LiteralPath (Join-Path $stage 'restore.txt')) {
            Copy-Item -LiteralPath (Join-Path $stage 'restore.txt') -Destination (Join-Path $stage 'run-01/desktop-restored-full.txt') -Force
            Get-Content -LiteralPath (Join-Path $stage 'restore.txt') |
                Where-Object { $_ -match '^Input desktop |^Benchmark desktop present ' } |
                Set-Content -LiteralPath (Join-Path $stage 'run-01/desktop-restored.txt')
        }
        Copy-Item -LiteralPath (Join-Path $stage 'run-01') -Destination (Join-Path $OutputDir 'run-01') -Recurse -Force
    }
    foreach ($log in @('run-01-error.txt', 'guard-stop.log', 'restore.txt')) {
        $p = Join-Path $stage $log
        if (Test-Path -LiteralPath $p) {
            Copy-Item -LiteralPath $p -Destination (Join-Path $OutputDir $log) -Force
        }
    }
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
    $timings.cleanup_end = [DateTime]::UtcNow.ToString('o')
    $timings | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $OutputDir 'windows-timings.json')
    if ($recoverExit -ne 0) { throw "Desktop recovery failed with exit code $recoverExit" }
}

if ($trialExit -ne 0) {
    Get-Content -LiteralPath (Join-Path $OutputDir 'run-01-error.txt'), (Join-Path $OutputDir 'guard-stop.log') -ErrorAction SilentlyContinue
    throw "Yoga benchmark trial failed with exit code $trialExit"
}

$receiptOut = Join-Path $OutputDir 'windows-candidate.json'
python (Join-Path $PSScriptRoot 'receipts.py') windows enquadre $meta.version arm64 `
    --package $setupPath `
    --installed-inventory $inventoryPath `
    --output $receiptOut `
    (Join-Path $OutputDir 'run-01')
if ($LASTEXITCODE) { throw "receipts.py failed ($LASTEXITCODE)" }
Write-Host "Windows candidate receipt written to $receiptOut"
