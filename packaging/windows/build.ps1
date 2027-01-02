param([Parameter(Mandatory)][string]$Target)
$ErrorActionPreference = 'Stop'

# Keep crate names and source lines in diagnostics without embedding the builder's profile.
cargo fetch --locked --target $Target
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$cargoHome = $env:CARGO_HOME ?? (Join-Path $HOME '.cargo')
$flags = Get-ChildItem (Join-Path $cargoHome 'registry/src') -Directory | ForEach-Object {
    "'--remap-path-prefix=$($_.FullName)=crates'"
}
# Cargo appends this array to the target's existing static CRT flags.
cargo build --locked --profile dist-windows --target $Target --config "target.$Target.rustflags=[$($flags -join ',')]"
exit $LASTEXITCODE
