param(
    [Parameter(Mandatory)][string]$Tool,
    [switch]$ProbeOnly
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Join-Path $env:RUNNER_TEMP 'benchmark'
$install = Join-Path $root 'app'
$output = Join-Path $root 'evidence'
New-Item -ItemType Directory $install | Out-Null
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
& "$vs\Common7\Tools\Launch-VsDevShell.ps1" -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
cl /nologo /Brepro /std:c11 "$PSScriptRoot/display-audit.c" "/Fe:$root/display-audit.exe" user32.lib dxgi.lib dxguid.lib shcore.lib wtsapi32.lib
if ($LASTEXITCODE) { throw 'Display audit build failed' }
cl /nologo /Brepro /std:c11 "$PSScriptRoot/../editor-fixture.c" "/Fe:$root/editor-fixture.exe" user32.lib gdi32.lib
if ($LASTEXITCODE) { throw 'Editor fixture build failed' }
& "$PSScriptRoot/display.ps1" -Output $root -Root $root
$env:RUSTFLAGS = '-C link-arg=/Brepro'
cargo build --release --locked --manifest-path bench/latency/Cargo.toml
if ($LASTEXITCODE) { throw 'Observer build failed' }
Copy-Item bench/latency/target/release/enquadre-bench-latency.exe "$root/capture-latency.exe"
Get-FileHash "$root/*.exe" | Format-List
if ($Tool -eq 'enquadre') {
    $meta = Get-Content artifact/metadata.json -Raw | ConvertFrom-Json
    if ($meta.commit -cne $env:BENCH_SHA -or $meta.version -cne $env:VERSION) { throw 'Wrong candidate build' }
    $package = (Resolve-Path "artifact/$($meta.package_file)").Path
    if ((Get-FileHash $package).Hash -ne $meta.package_sha256) { throw 'Installer SHA-256 mismatch' }
    $process = Start-Process $package -ArgumentList @('/S', "/D=$install") -PassThru
    if (!$process.WaitForExit(60000) -or $process.ExitCode) { throw 'Enquadre installation failed' }
    # The observer selects to 60% of the pinned desktop. Edit is 32 px left and 28 px below it.
    $pin = @{
        name='enquadre'; version=$meta.version; executable='Enquadre.exe'; executable_sha256=$meta.exe_sha256
        shortcut='ctrl+shift+f10'; editor_step='click@1120/676'; processes=@('Enquadre.exe'); window_style='Hidden'
    }
    $receipt = 'windows-candidate.json'
} else {
    $roster = Get-Content "$PSScriptRoot/roster.json" -Raw | ConvertFrom-Json -AsHashtable
    $pin = $roster[$Tool]
    if (!$pin) { throw "Unknown competitor $Tool" }
    $package = Join-Path $root $pin.package.path
    Invoke-WebRequest $pin.url -OutFile $package -TimeoutSec 120
    if ((Get-FileHash $package).Hash -ne $pin.package.sha256) { throw 'Competitor SHA-256 mismatch' }
    if ($Tool -eq 'lightshot') {
        $process = Start-Process $package -ArgumentList @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-',"/DIR=$install",'/NOCLOSEAPPLICATIONS','/NORESTARTAPPLICATIONS') -PassThru
        if (!$process.WaitForExit(60000) -or $process.ExitCode) { throw 'Lightshot installation failed' }
        Get-Process Lightshot -ErrorAction SilentlyContinue | Where-Object { $_.Path.StartsWith($install) } | Stop-Process -Force
    } else {
        [IO.Compression.ZipFile]::ExtractToDirectory($package,$install)
    }
    $receipt = 'receipt.json'
}
$pin | ConvertTo-Json -Depth 8 | Set-Content "$root/tool.json"
$inventory = @(Get-ChildItem $install -File -Recurse | Sort-Object FullName | ForEach-Object {
    @{path=[IO.Path]::GetRelativePath($install, $_.FullName).Replace('\','/'); bytes=$_.Length; sha256=(Get-FileHash $_).Hash.ToLowerInvariant()}
})
ConvertTo-Json -InputObject $inventory | Set-Content "$root/inventory.json"
try {
    & "$PSScriptRoot/measure.ps1" -Root $root -Output $output -ProbeOnly:$ProbeOnly
} finally {
    & "$root/display-audit.exe" | Tee-Object -FilePath "$output/desktop-restored.txt"
    if ($LASTEXITCODE -or (Compare-Object (Get-Content "$root/display-pin.tsv") (Get-Content "$output/desktop-restored.txt") -CaseSensitive)) {
        throw 'Console or display changed during measurement'
    }
}
if ($ProbeOnly) { return }
$processes = Get-Content "$output/process-architectures.json" -Raw | ConvertFrom-Json
$architecture = if ($processes | Where-Object process_machine -ne 0) { 'x86' } else { 'x64' }
python "$PSScriptRoot/../receipts.py" windows $pin.name $pin.version $architecture --package $package --installed-inventory "$root/inventory.json" --output "$root/$receipt" $output
if ($LASTEXITCODE) { throw 'Windows receipt validation failed' }
