param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference='Stop'
$image=[ordered]@{}
foreach ($name in @('ImageOS','ImageVersion','ImageRelease','IMAGE_VERSION')) {
    $value=[Environment]::GetEnvironmentVariable($name)
    if ($value) { $image[$name]=$value }
}
$image.os_revision=(Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').UBR
$runner=[ordered]@{}
foreach ($name in @('RUNNER_NAME','RUNNER_OS','RUNNER_ARCH','RUNNER_ENVIRONMENT','GITHUB_RUN_ID','GITHUB_RUN_ATTEMPT','GITHUB_JOB','GITHUB_SHA','GITHUB_WORKFLOW','GITHUB_REPOSITORY')) {
    $value=[Environment]::GetEnvironmentVariable($name)
    if ($value) { $runner[$name]=$value }
}
$modules=@(Get-CimInstance Win32_PhysicalMemory | Select-Object Capacity)
$configured=if ($modules.Count) { [long](($modules | Measure-Object Capacity -Sum).Sum) } else { $null }
[ordered]@{
    schema=1;provider='github-hosted';runner_label='windows-2025'
    configured_memory_bytes=$configured;image=$image;runner=$runner
} | ConvertTo-Json -Depth 6 | Set-Content (Join-Path $Output 'runner-environment.json')
