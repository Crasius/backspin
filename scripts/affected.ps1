# What a change touches, for the ship (rule `crates`, Ship): which shipped programs a change
# rebuilds, so only what changed is built, stopped and replaced.
#
#   pwsh -NoProfile -File scripts/affected.ps1 -Base <ref> [-Head <ref>] [-WorkingTree] [-Exclude <paths>] [-Json]
#   pwsh -NoProfile -File scripts/affected.ps1 -SelfTest
#
# From the files that differ between -Base and -Head (with -WorkingTree also the uncommitted and
# untracked files) and from `cargo metadata --no-deps` (no build, under a second); -Base and -Head
# may be tree objects too, and -Exclude
# leaves the named paths out of that list:
# - changed:  the workspace crates that own a changed file. A change to the files every crate
#             builds with (root Cargo.toml and Cargo.lock, .cargo/, toolchain, clippy.toml,
#             rustfmt.toml) changes every crate, with these exceptions: a Cargo.lock change
#             to workspace entries only changes those crates; in the root Cargo.toml (both
#             manifests parsed as TOML, so comments and layout count for nothing) a change to
#             `[workspace.package]` fields that only describe the package (licence, description,
#             links, authors, readme, keywords, categories) changes only the crates whose sources
#             read one of those fields (`CARGO_PKG_LICENSE` and the like), and a change to a
#             `[profile.*]` section the check does not build with (every profile but `dev` and
#             `test` and what they inherit from: `release` and the custom ones) changes no crate
#             (see binaries). Its version and everything else that builds (dependencies, the `dev`
#             and `test` profiles, lints, members, edition, rust-version) still changes every
#             crate. A file outside every crate (the root LICENSE, everything under assets/) changes
#             only the crates whose sources name it, or a folder that holds it, by a relative `../`
#             literal: `include_str!`/`include_bytes!`, a `concat!` folder prefix, a build.rs path
#             (Get-Embedders). Such a file nobody names (an icon's build script, an SVG master),
#             docs, scripts, rules and tmp/ change none.
# - binaries: the shipped programs whose code changed: bsp-app, bsp-recorder, bsp-host and
#             bsp-addon-compile whose crate or a normal or build dependency of it changed
#             (scripts/ship.ps1), `addons` when the packages of the add-ons may have changed: a file
#             under addons/, a crate its workspace names or one of its dependencies, what compiles
#             a module (bsp-wasm) or the tool that packs them (backspin-tool) itself, and
#             each one whose Cargo profile changed or inherits from a changed one (a `release`
#             change reaches `ship` too). Which profile builds which program comes from the
#             program table of scripts/ship.ps1 at -Head; a program it cannot tell counts as
#             changed.
# Prints `changed: ...`, `binaries: ...`, `files: <n>`; -Json prints the same as one JSON object
# (with `Packages`, every workspace crate). Dot-source it with -Base to get `$Affected` in a caller.
# -SelfTest runs the root manifest's and the profiles' cases on fixture manifests and fixture
# ship.ps1 program tables, and the embedder cases on HEAD's crates (which crates name a file under
# assets/), and exits 1 on a failed one.
# The TOML is read by Python's tomllib (Python 3.11 or later on PATH as `python`).

[CmdletBinding(DefaultParameterSetName = 'Run')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Run')] [string]$Base,
    [Parameter(ParameterSetName = 'Run')] [string]$Head = 'HEAD',
    [Parameter(ParameterSetName = 'Run')] [switch]$WorkingTree,
    [Parameter(ParameterSetName = 'Run')] [string[]]$Exclude = @(),
    [Parameter(ParameterSetName = 'Run')] [switch]$Json,
    [Parameter(Mandatory, ParameterSetName = 'SelfTest')] [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot

# The `[workspace.package]` fields that only describe a package, and the variable Cargo hands each
# crate's build for it (keywords and categories reach no build).
$describing = [ordered]@{
    'license' = 'CARGO_PKG_LICENSE'; 'license-file' = 'CARGO_PKG_LICENSE_FILE'
    'description' = 'CARGO_PKG_DESCRIPTION'; 'repository' = 'CARGO_PKG_REPOSITORY'
    'authors' = 'CARGO_PKG_AUTHORS'; 'homepage' = 'CARGO_PKG_HOMEPAGE'
    'readme' = 'CARGO_PKG_README'; 'keywords' = $null; 'categories' = $null
}

# The profiles the local check builds with (scripts/rust-check.sh: clippy and the test build use
# `dev`, cargo test `test`); a change to them, or to a profile they inherit from, changes every crate.
$checkProfiles = 'dev', 'test'

# How the root manifest changed from the TOML text $before to $after: Build is true when anything
# but a describing `[workspace.package]` field or a profile the check does not build with differs;
# Describing lists the describing fields that differ, Profiles the profiles outside the check that
# differ (added and removed ones too), and Chains each profile's inheritance chain, itself first
# (from both manifests; `test` inherits `dev` and `bench` `release` without saying so).
function Compare-RootManifest([string]$before, [string]$after) {
    $code = @'
import json, sys, tomllib
describing = set(sys.argv[3].split(','))
implicit = {'test': 'dev', 'bench': 'release'}
def load(path):
    with open(path, 'rb') as file:
        return tomllib.load(file)
docs = [load(sys.argv[1]), load(sys.argv[2])]
def chain(profiles, name):
    out = []
    while name and name not in out:
        out.append(name)
        name = profiles.get(name, {}).get('inherits', implicit.get(name))
    return out
names = set(implicit) | {'dev', 'release'} | {n for d in docs for n in d.get('profile', {})}
chains = {n: [] for n in sorted(names)}
for doc in docs:
    for n in names:
        chains[n] += [p for p in chain(doc.get('profile', {}), n) if p not in chains[n]]
checked = {p for n in sys.argv[4].split(',') for p in chains[n]}
def split(doc):
    doc = dict(doc)
    workspace = dict(doc.get('workspace', {}))
    package = dict(workspace.get('package', {}))
    fields = {key: package.pop(key) for key in list(package) if key in describing}
    workspace['package'] = package
    doc['workspace'] = workspace
    profiles = dict(doc.get('profile', {}))
    other = {name: profiles.pop(name) for name in list(profiles) if name not in checked}
    doc['profile'] = profiles
    return doc, fields, other
(build_a, fields_a, other_a), (build_b, fields_b, other_b) = split(docs[0]), split(docs[1])
changed = sorted(key for key in set(fields_a) | set(fields_b) if fields_a.get(key) != fields_b.get(key))
profiles = sorted(name for name in set(other_a) | set(other_b) if other_a.get(name) != other_b.get(name))
print(json.dumps({'Build': build_a != build_b, 'Describing': changed, 'Profiles': profiles, 'Chains': chains}))
'@
    $files = @([IO.Path]::GetTempFileName(), [IO.Path]::GetTempFileName())
    try {
        [IO.File]::WriteAllText($files[0], $before)
        [IO.File]::WriteAllText($files[1], $after)
        $out = python -I -c $code $files[0] $files[1] ($describing.Keys -join ',') ($checkProfiles -join ',')
        if ($LASTEXITCODE -ne 0) { throw 'affected: the root Cargo.toml did not parse as TOML' }
    } finally {
        Remove-Item -LiteralPath $files -Force
    }
    $result = $out | ConvertFrom-Json -AsHashtable
    [pscustomobject]@{
        Build = [bool]$result.Build; Describing = @($result.Describing)
        Profiles = @($result.Profiles); Chains = $result.Chains
    }
}

# The Cargo profile each shipped program builds with, read from the program table of
# scripts/ship.ps1's text $text: crate -> profile, $null where the script cannot tell. Each
# `@{ Crate = ...; Profile = ... }` entry counts: a literal crate names that program, a computed
# one (a loop) stands for every program no literal names; a profile is a literal or a
# variable the script assigns a literal. An entry without `Profile` builds with the one profile the
# script's cargo calls name (`--release`, `--profile <name>`), if it names exactly one.
function Get-ShipProfiles([string]$text, [string[]]$programs) {
    $result = [ordered]@{}
    $programs | ForEach-Object { $result[$_] = $null }
    if (-not $text) { return $result }
    $ast = [Management.Automation.Language.Parser]::ParseInput($text, [ref]$null, [ref]$null)
    # The expression a statement is, or $null when it is a command or a pipeline.
    $expression = { param($statement)
        if ($statement -is [Management.Automation.Language.PipelineAst] -and $statement.PipelineElements.Count -eq 1) { $statement = $statement.PipelineElements[0] }
        if ($statement -is [Management.Automation.Language.CommandExpressionAst]) { $statement.Expression } }
    $vars = @{}
    foreach ($a in $ast.FindAll({ param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] }, $true)) {
        $value = & $expression $a.Right
        if ($a.Left -is [Management.Automation.Language.VariableExpressionAst] -and
            $value -is [Management.Automation.Language.StringConstantExpressionAst]) { $vars[$a.Left.VariablePath.UserPath] = $value.Value }
    }
    $named = @([regex]::Matches($text, '--release\b|--profile\s+([A-Za-z][\w-]*)') |
        ForEach-Object { if ($_.Groups[1].Success) { $_.Groups[1].Value } else { 'release' } } | Sort-Object -Unique)
    $fallback = if ($named.Count -eq 1) { $named[0] } else { $null }
    $literal = @{}
    $computed = $null
    $hasComputed = $false
    foreach ($table in $ast.FindAll({ param($n) $n -is [Management.Automation.Language.HashtableAst] }, $true)) {
        $pairs = @{}
        foreach ($pair in $table.KeyValuePairs) {
            if ($pair.Item1 -is [Management.Automation.Language.StringConstantExpressionAst]) {
                $pairs[$pair.Item1.Value] = & $expression $pair.Item2
            }
        }
        if (-not $pairs.ContainsKey('Crate')) { continue }
        $profileAst = $pairs['Profile']
        $profile = if (-not $pairs.ContainsKey('Profile')) { $fallback }
                   elseif ($profileAst -is [Management.Automation.Language.StringConstantExpressionAst]) { $profileAst.Value }
                   elseif ($profileAst -is [Management.Automation.Language.VariableExpressionAst]) { $vars[$profileAst.VariablePath.UserPath] }
                   else { $null }
        if ($pairs['Crate'] -is [Management.Automation.Language.StringConstantExpressionAst]) { $literal[$pairs['Crate'].Value] = $profile }
        else { $hasComputed = $true; $computed = $profile }
    }
    foreach ($p in $programs) {
        $result[$p] = if ($literal.ContainsKey($p)) { $literal[$p] } elseif ($hasComputed) { $computed } else { $null }
    }
    $result
}

# The shipped programs a change to the profiles $changes.Profiles rebuilds: those whose profile
# ($profiles, from Get-ShipProfiles) is one of them or inherits from one, and every program whose
# profile is unknown.
function Get-ProfilePrograms($changes, $profiles) {
    if (-not $changes.Profiles) { return @() }
    @($profiles.Keys | Where-Object {
        $p = $profiles[$_]
        $chain = if ($p -and $changes.Chains.ContainsKey($p)) { @($changes.Chains[$p]) } else { @($p) }
        -not $p -or ($chain | Where-Object { $_ -in $changes.Profiles })
    })
}

if ($SelfTest) {
    $manifest = @'
[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.3.0"
edition = "2024"
license = "MIT"

[workspace.dependencies]
serde = "1.0.200"

[profile.release]
lto = "thin"

[profile.dev.package."*"]
opt-level = 2

[profile.profiling]
inherits = "release"
debug = "line-tables-only"
'@
    $ship = "`n[profile.ship]`ninherits = `"release`"`nlto = false`n"
    # The program tables of scripts/ship.ps1: one `--release` for all (the older form), and the
    # recorder with `release`, the app and what a loop adds with `ship` through a variable.
    $shipAll = @'
$found = @([pscustomobject]@{ Crate = 'bsp-app'; Built = 'backspin.exe' }, [pscustomobject]@{ Crate = 'bsp-recorder'; Built = 'backspin-recorder.exe' })
foreach ($dir in $dirs) { $found += [pscustomobject]@{ Crate = $dir.Name; Built = "backspin-$($dir.Name).exe" } }
$builds += "cargo build --release $parts"
'@
    $shipSplit = @'
$uiProfile = 'ship'
$found = @([pscustomobject]@{ Crate = 'bsp-app'; Profile = $uiProfile }, [pscustomobject]@{ Crate = 'bsp-recorder'; Profile = 'release' })
foreach ($dir in $dirs) { $found += [pscustomobject]@{ Crate = $dir.Name; Profile = $uiProfile } }
$sh += 'cargo build --profile {4} {1}' -f $b.Target, $b.Packages, $b.Name, $i, $b.Profile
'@
    $programs = 'bsp-app', 'bsp-host', 'bsp-recorder'
    $cases = @(
        @{ Name = 'licence only, with a comment'; Build = $false; Describing = 'license license-file'
           After = $manifest.Replace('license = "MIT"', "# Proprietary.`nlicense-file = `"LICENSE`"") }
        @{ Name = 'layout only'; Build = $false; Describing = ''
           After = $manifest.Replace('members = ["crates/*"]', "members = [`n    `"crates/*`",`n]") }
        @{ Name = 'dependency'; Build = $true; Describing = ''
           After = $manifest.Replace('1.0.200', '1.0.201') }
        @{ Name = 'version'; Build = $true; Describing = ''
           After = $manifest.Replace('0.3.0', '0.4.0') }
        @{ Name = 'version and licence'; Build = $true; Describing = 'license'
           After = $manifest.Replace('0.3.0', '0.4.0').Replace('"MIT"', '"MIT OR Apache-2.0"') }
        @{ Name = 'dev dependency profile'; Build = $true; Describing = ''
           After = $manifest.Replace('opt-level = 2', 'opt-level = 3') }
        @{ Name = 'test profile added'; Build = $true; Describing = ''
           After = $manifest + "`n[profile.test]`nopt-level = 1`n" }
        @{ Name = 'release, one --release'; Build = $false; Describing = ''; Profiles = 'release'; Ship = $shipAll
           Programs = 'bsp-app bsp-host bsp-recorder'; After = $manifest.Replace('lto = "thin"', 'lto = "fat"') }
        @{ Name = 'release, split ship'; Build = $false; Describing = ''; Profiles = 'release'; Ship = $shipSplit; Base = $manifest + $ship
           Programs = 'bsp-app bsp-host bsp-recorder'; After = ($manifest + $ship).Replace('lto = "thin"', 'lto = "fat"') }
        @{ Name = 'ship added, split ship'; Build = $false; Describing = ''; Profiles = 'ship'; Ship = $shipSplit
           Programs = 'bsp-app bsp-host'; After = $manifest + $ship }
        @{ Name = 'ship added, no ship.ps1'; Build = $false; Describing = ''; Profiles = 'ship'; Ship = ''
           Programs = 'bsp-app bsp-host bsp-recorder'; After = $manifest + $ship }
        @{ Name = 'profiling, split ship'; Build = $false; Describing = ''; Profiles = 'profiling'; Ship = $shipSplit
           Programs = ''; After = $manifest.Replace('"line-tables-only"', 'true') }
        @{ Name = 'profiling and dev'; Build = $true; Describing = ''; Profiles = 'profiling'; Ship = $shipSplit
           Programs = ''; After = $manifest.Replace('"line-tables-only"', 'true').Replace('opt-level = 2', 'opt-level = 3') }
    )
    $failed = 0
    foreach ($case in $cases) {
        $got = Compare-RootManifest $(if ($case.Base) { $case.Base } else { $manifest }) $case.After
        $built = @(Get-ProfilePrograms $got (Get-ShipProfiles $case.Ship $programs) | Sort-Object) -join ' '
        $ok = $got.Build -eq $case.Build -and ($got.Describing -join ' ') -eq $case.Describing -and
              ($got.Profiles -join ' ') -eq "$($case.Profiles)" -and (-not $case.ContainsKey('Programs') -or $built -eq $case.Programs)
        if (-not $ok) { $failed++ }
        "$(if ($ok) { 'PASS' } else { 'FAIL' }) $($case.Name): build $($got.Build), describing '$($got.Describing -join ' ')', profiles '$($got.Profiles -join ' ')', programs '$built'"
    }
    # The embedder cases run on HEAD's crates below, once Get-Embedders is defined.
    $files = @()
} else {
    $files = @(git -C $repo diff --name-only --no-renames $Base $Head)
    if ($LASTEXITCODE -ne 0) { throw "affected: git diff $Base $Head failed" }
    if ($WorkingTree) {
        $files += @(git -C $repo diff --name-only --no-renames HEAD)
        $files += @(git -C $repo ls-files --others --exclude-standard)
    }
    $files = @($files | Where-Object { $_ -and $_ -notin $Exclude } | Sort-Object -Unique)
}

$meta = cargo metadata --format-version 1 --no-deps --manifest-path (Join-Path $repo 'Cargo.toml') | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'affected: cargo metadata failed' }
$root = $meta.workspace_root.TrimEnd('\', '/')
$packages = @{}
foreach ($p in $meta.packages) {
    $dir = (Split-Path -Parent $p.manifest_path).Substring($root.Length).TrimStart('\', '/').Replace('\', '/')
    $local = @($p.dependencies | Where-Object { $_.path })
    $packages[$p.name] = [pscustomobject]@{
        Dir     = "$dir/"
        Runtime = @($local | Where-Object { $_.kind -ne 'dev' } | ForEach-Object { $_.name })
    }
}

$shipped = @('addons', 'bsp-addon-compile', 'bsp-app', 'bsp-host', 'bsp-recorder')
$profilePrograms = @()

$global = '^(Cargo\.(toml|lock)$|\.cargo/|rust-toolchain|clippy\.toml$|\.?rustfmt\.toml$)'
$changed = [System.Collections.Generic.HashSet[string]]::new()

# The crate that owns the file at $path, or $null.
function Get-Owner([string]$path) {
    $packages.GetEnumerator() | Where-Object { $path.StartsWith($_.Value.Dir) } |
        Sort-Object { $_.Value.Dir.Length } -Descending | Select-Object -First 1
}

# A root Cargo.toml change that builds nothing differently changes only the crates whose sources
# read a describing field that changed; the file then leaves the list (header).
if ($files -contains 'Cargo.toml') {
    $before = (git -C $repo show "${Base}:Cargo.toml") -join "`n"
    $after = if ($WorkingTree) { Get-Content -Raw (Join-Path $repo 'Cargo.toml') }
             else { (git -C $repo show "${Head}:Cargo.toml") -join "`n" }
    $manifestChange = Compare-RootManifest $before $after
    if ($manifestChange.Profiles) {
        $shipText = if ($WorkingTree) { Get-Content -Raw (Join-Path $repo 'scripts/ship.ps1') -ErrorAction SilentlyContinue }
                    else { (git -C $repo show "${Head}:scripts/ship.ps1" 2>$null) -join "`n" }
        $profilePrograms = Get-ProfilePrograms $manifestChange (Get-ShipProfiles $shipText $shipped)
    }
    if (-not $manifestChange.Build) {
        $variables = @($manifestChange.Describing | ForEach-Object { $describing[$_] } | Where-Object { $_ })
        if ($variables) {
            $pattern = '\b(' + ($variables -join '|') + ')\b'
            $readers = if ($WorkingTree) { @(git -C $repo grep -l --untracked -E $pattern -- '*.rs') }
                       else { @(git -C $repo grep -l -E $pattern $Head -- '*.rs' | ForEach-Object { $_.Substring($Head.Length + 1) }) }
            foreach ($reader in $readers) {
                $owner = Get-Owner $reader
                if ($owner) { [void]$changed.Add($owner.Key) }
            }
        }
        $files = @($files | Where-Object { $_ -ne 'Cargo.toml' })
    }
}

# The `[[package]]` entries of Cargo.lock at <ref> ('' = the working tree), as name -> entry text.
function Get-LockEntries([string]$ref) {
    $text = if ($ref) { (git -C $repo show "${ref}:Cargo.lock") -join "`n" }
            else { Get-Content -Raw (Join-Path $repo 'Cargo.lock') }
    $entries = @{}
    foreach ($block in ($text -split '\[\[package\]\]' | Select-Object -Skip 1)) {
        if ($block -match 'name = "([^"]+)"\s*\nversion = "([^"]+)"') { $entries["$($Matches[1]) $($Matches[2])"] = $block.Trim() }
    }
    $entries
}

# A Cargo.lock change that touches only workspace entries (a crate added, removed or its local
# dependencies changed) changes only those crates; any external package added, removed or moved
# changes every crate.
if ($files -contains 'Cargo.lock' -and -not ($files | Where-Object { $_ -ne 'Cargo.lock' -and $_ -match $global })) {
    $before = Get-LockEntries $Base
    $after = Get-LockEntries $(if ($WorkingTree) { '' } else { $Head })
    $keys = @($before.Keys) + @($after.Keys) | Sort-Object -Unique
    $diff = @($keys | Where-Object { $before[$_] -ne $after[$_] })
    $external = @($diff | Where-Object { -not $packages.ContainsKey(($_ -split ' ')[0]) })
    if ($external.Count -eq 0) {
        $diff | ForEach-Object { [void]$changed.Add(($_ -split ' ')[0]) }
        $files = @($files | Where-Object { $_ -ne 'Cargo.lock' })
    }
}

# The crates whose sources name the file at $path, outside every crate, by a relative string
# literal that climbs out with `../`, each resolved from its source file: an `include_str!` or
# `include_bytes!` of the file (the root LICENSE in the About page, a tray icon), a folder literal
# ending in `/` that holds it, narrowed by the closing literal of its `concat!` (ui-theme's
# `concat!` over `assets/ui-icons/` and `.svg`), or a build script's
# path (the exe icon and manifest in build.rs, which runs in its crate's folder, its own).
function Get-Embedders([string]$path) {
    $top = [regex]::Escape(($path -split '/')[0])
    $pattern = '"(\.\./)+' + $top + '(/[^"]*)?"'
    $hits = if ($WorkingTree) { @(git -C $repo grep --untracked -E $pattern -- '*.rs') }
            else { @(git -C $repo grep -E $pattern $Head -- '*.rs' | ForEach-Object { $_.Substring($Head.Length + 1) }) }
    $want = [IO.Path]::GetFullPath((Join-Path $repo $path))
    foreach ($hit in $hits) {
        $source, $line = $hit -split ':', 2
        foreach ($m in [regex]::Matches($line, $pattern)) {
            $literal = $m.Value.Trim('"')
            $target = [IO.Path]::GetFullPath((Join-Path (Join-Path $repo (Split-Path -Parent $source)) $literal))
            # A folder literal holds the file; a closing literal of its `concat!` (".svg") narrows it.
            $tail = if ($line.Substring($m.Index + $m.Length) -match '^[^)"]*"([^"]+)"\s*\)') { $Matches[1] } else { '' }
            $holds = $literal.EndsWith('/') -and $want.StartsWith($target, [StringComparison]::OrdinalIgnoreCase) -and
                     $want.EndsWith($tail, [StringComparison]::OrdinalIgnoreCase)
            if ($holds -or $target -eq $want) { Get-Owner $source }
        }
    }
}

# Files outside every crate on HEAD and the crates that must name them (Get-Embedders). Why: assets/
# once counted as global, so a new UI icon checked, built and shipped the whole workspace.
if ($SelfTest) {
    $cases = @(
        @{ Path = 'assets/ui-icons/coffee.svg'; Crates = 'ui-theme' }
        @{ Path = 'assets/ui-icons/x.svg'; Crates = 'bsp-recorder ui-theme' }
        @{ Path = 'assets/ui-icons/build.py'; Crates = '' }
        @{ Path = 'assets/icon/backspin.ico'; Crates = 'bsp-app bsp-recorder bsp-setup' }
        @{ Path = 'assets/notices/THIRD-PARTY-NOTICES.txt'; Crates = 'bsp-app ui-settings' }
    )
    foreach ($case in $cases) {
        $got = @(Get-Embedders $case.Path | ForEach-Object { $_.Key } | Sort-Object -Unique) -join ' '
        $ok = $got -eq $case.Crates
        if (-not $ok) { $failed++ }
        "$(if ($ok) { 'PASS' } else { 'FAIL' }) embedders of $($case.Path): '$got'"
    }
    exit [int]($failed -gt 0)
}

foreach ($file in $files) {
    if ($file -match $global) { $packages.Keys | ForEach-Object { [void]$changed.Add($_) }; break }
    $owner = Get-Owner $file
    if ($owner) { [void]$changed.Add($owner.Key); continue }
    Get-Embedders $file | ForEach-Object { [void]$changed.Add($_.Key) }
}

# The crates that reach one of $from through dependencies of the kind $kind, $from included.
function Get-Dependents([string[]]$from, [string]$kind) {
    $reach = [System.Collections.Generic.HashSet[string]]::new([string[]]$from)
    do {
        $grew = $false
        foreach ($name in $packages.Keys) {
            if ($reach.Contains($name)) { continue }
            if ($packages[$name].$kind | Where-Object { $reach.Contains($_) }) { [void]$reach.Add($name); $grew = $true }
        }
    } while ($grew)
    return @($reach)
}

$changedList = @($changed | Sort-Object)
$runtime = Get-Dependents $changedList 'Runtime'
# The packages of the add-ons (header).
$named = @([regex]::Matches((Get-Content -Raw (Join-Path $repo 'addons/Cargo.toml')), 'path = "\.\./crates/([^"]+)"') |
    ForEach-Object { $_.Groups[1].Value })
if (($files -match '^addons/') -or 'backspin-tool' -in $changedList -or ($runtime | Where-Object { $_ -eq 'bsp-wasm' -or $_ -in $named })) {
    $runtime += 'addons'
}
$binaries = @($shipped | Where-Object { $_ -in $runtime -or $_ -in $profilePrograms })

$Affected = [pscustomobject]@{
    Base = $Base; Head = $Head; Files = $files.Count
    Changed = $changedList; Binaries = $binaries; Packages = @($packages.Keys | Sort-Object)
}
if ($MyInvocation.InvocationName -ne '.') {
    if ($Json) { $Affected | ConvertTo-Json -Compress }
    else {
        "changed: $($changedList -join ' ')"
        "binaries: $($binaries -join ' ')"
        "files: $($files.Count)"
    }
}
