$ErrorActionPreference = 'Stop'
$source = (Resolve-Path "$PSScriptRoot/../../LICENSE").Path
$archive = Join-Path $env:RUNNER_TEMP 'LICENSE.zip'
$zip = [IO.Compression.ZipFile]::Open($archive, 'Create')
try {
    $entry = $zip.CreateEntry('LICENSE.txt', [IO.Compression.CompressionLevel]::SmallestSize)
    $entry.LastWriteTime = [DateTimeOffset]::UnixEpoch.AddYears(10)
    $stream = $entry.Open()
    try { $stream.Write([IO.File]::ReadAllBytes($source)) } finally { $stream.Dispose() }
} finally {
    $zip.Dispose()
}
$archive
