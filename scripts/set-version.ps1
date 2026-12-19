# Sets the release version in every place that carries it (docs/release.md, Cut a release):
# `version` in `[workspace.package]` of the root `Cargo.toml`, which every crate and so every
# program's file properties and an add-on's `Hello` take, the `version` of every
# `crates/addon-*/addon.json`, which the base reads before it starts the add-on and which must equal
# the program's (each add-on's test `the_shipped_manifest_is_the_programs_and_the_base_accepts_it`),
# and `Cargo.lock` through `cargo update --workspace --offline`, which changes only the workspace
# crates' versions and compiles nothing.
#
#   pwsh -NoProfile -File scripts/set-version.ps1 -Version X.Y.Z
#
# Why one step: a bump that sets Cargo.toml and Cargo.lock by hand and leaves the add-on manifests
# at the old version fails the add-ons' tests on main. `ci/build-release.sh` refuses a
# release whose manifests name another version than Cargo.toml.

[CmdletBinding()]
param([Parameter(Mandatory)] [string]$Version)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot

if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "set-version: '$Version' is not X.Y.Z" }

# Rewrites the one line of $path that $pattern matches, or fails: a file whose shape changed must
# not be skipped silently. Keeps the file's bytes otherwise (line endings, no BOM).
function Set-Line([string]$path, [string]$pattern, [string]$replacement) {
    $text = [IO.File]::ReadAllText($path)
    $found = [regex]::Matches($text, $pattern, 'Multiline')
    if ($found.Count -ne 1) { throw "set-version: $path has $($found.Count) lines matching $pattern, expected 1" }
    [IO.File]::WriteAllText($path, [regex]::Replace($text, $pattern, $replacement, 'Multiline'))
    Write-Output "set $path"
}

# The first `version = ` after `[workspace.package]`, before the next table.
$cargo = Join-Path $repo 'Cargo.toml'
Set-Line $cargo '(?<=^\[workspace\.package\]\r?\n(?:(?!\[)[^\n]*\n)*?)^version = "[^"]*"' "version = `"$Version`""

# The manifest's top-level `version`: two spaces deep, as every addon.json is laid out.
$manifests = @(Get-ChildItem -Path (Join-Path $repo 'crates') -Directory -Filter 'addon-*' |
    ForEach-Object { Join-Path $_.FullName 'addon.json' })
foreach ($manifest in $manifests) {
    if (-not (Test-Path -LiteralPath $manifest)) { throw "set-version: $manifest is missing" }
    Set-Line $manifest '^  "version": "[^"]*"' "  `"version`": `"$Version`""
}

cargo update --workspace --offline --manifest-path $cargo
if ($LASTEXITCODE -ne 0) { throw 'set-version: cargo update --workspace --offline failed' }
Write-Output "version $Version"
