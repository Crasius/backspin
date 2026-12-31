# Sets the release version in every place that carries it (docs/release.md, Cut a release):
# `version` in `[workspace.package]` of the root `Cargo.toml`, which every crate and so every
# program's file properties take, and both `Cargo.lock` (`addons/` names the SDK's crates) through
# `cargo update --workspace --offline`, which changes only the workspace crates' versions and
# compiles nothing. The add-ons have versions of their own.
#
#   pwsh -NoProfile -File scripts/set-version.ps1 -Version X.Y.Z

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
Set-Line (Join-Path $repo 'Cargo.toml') '(?<=^\[workspace\.package\]\r?\n(?:(?!\[)[^\n]*\n)*?)^version = "[^"]*"' "version = `"$Version`""
foreach ($folder in $repo, (Join-Path $repo 'addons')) {
    $cargo = Join-Path $folder 'Cargo.toml'
    cargo update --workspace --offline --manifest-path $cargo
    if ($LASTEXITCODE -ne 0) { throw "set-version: cargo update --workspace --offline failed for $cargo" }
}
Write-Output "version $Version"
