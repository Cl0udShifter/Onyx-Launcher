<#
.SYNOPSIS
    Builds, verifies, copies the local standalone executable, and publishes a GitHub Release for Onyx Launcher.

.EXAMPLE
    .\release.ps1
    Builds and publishes the current version in Cargo.toml / package.json / tauri.conf.json.

.EXAMPLE
    .\release.ps1 -Version 0.2.0
    Bumps version to 0.2.0 across Cargo.toml, package.json, and src-tauri/tauri.conf.json, commits, pushes, and publishes v0.2.0.

.EXAMPLE
    .\release.ps1 -Version 0.2.0-beta.1 -Prerelease
    Publishes a pre-release on GitHub Releases.

.EXAMPLE
    .\release.ps1 -SkipRelease
    Only runs checks, builds, and updates Onyx-Launcher.exe locally without creating a GitHub Release.
#>
[CmdletBinding()]
param(
    [string]$Version,
    [string]$Notes,
    [switch]$Prerelease,
    [switch]$SkipChecks,
    [switch]$SkipRelease
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

function Write-Utf8NoBom {
    param(
        [string]$Path,
        [string]$Content
    )
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $utf8NoBom)
}

function Invoke-Step {
    param(
        [string]$Label,
        [scriptblock]$Action
    )
    Write-Host "`n==> $Label" -ForegroundColor Cyan
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "Step failed ($LASTEXITCODE): $Label"
    }
}

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location $root

try {
    $tauriConfPath = Join-Path $root "src-tauri\tauri.conf.json"
    $packageJsonPath = Join-Path $root "package.json"
    $cargoTomlPath = Join-Path $root "Cargo.toml"

    $tauriConf = Get-Content $tauriConfPath -Raw | ConvertFrom-Json
    $currentVersion = [string]$tauriConf.version

    if ([string]::IsNullOrWhiteSpace($Version)) {
        $targetVersion = $currentVersion
    } else {
        $targetVersion = $Version.Trim().TrimStart("v", "V")
        if ($targetVersion -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$') {
            throw "Invalid SemVer version: '$targetVersion' (expected e.g. 0.2.0 or 0.2.0-beta.1)"
        }
    }

    $bumped = $targetVersion -ne $currentVersion
    if ($bumped) {
        Write-Host "==> Bumping version: $currentVersion -> $targetVersion" -ForegroundColor Cyan

        # 1. Cargo.toml ([workspace.package] version)
        $cargoRaw = Get-Content $cargoTomlPath -Raw
        $cargoUpdated = [regex]::Replace(
            $cargoRaw,
            '(?m)^version\s*=\s*"[^"]+"',
            "version = `"$targetVersion`"",
            1
        )
        Write-Utf8NoBom -Path $cargoTomlPath -Content $cargoUpdated

        # 2. package.json
        $pkgRaw = Get-Content $packageJsonPath -Raw
        $pkgUpdated = [regex]::Replace(
            $pkgRaw,
            '"version"\s*:\s*"[^"]+"',
            "`"version`": `"$targetVersion`"",
            1
        )
        Write-Utf8NoBom -Path $packageJsonPath -Content $pkgUpdated

        # 3. src-tauri/tauri.conf.json
        $tauriRaw = Get-Content $tauriConfPath -Raw
        $tauriUpdated = [regex]::Replace(
            $tauriRaw,
            '"version"\s*:\s*"[^"]+"',
            "`"version`": `"$targetVersion`"",
            1
        )
        Write-Utf8NoBom -Path $tauriConfPath -Content $tauriUpdated
    }

    if (-not $SkipChecks) {
        Invoke-Step "Rust lint (cargo clippy)" {
            cargo clippy --workspace --all-targets -- -D warnings
        }
        Invoke-Step "Rust tests & TypeScript bindings export (cargo test)" {
            cargo test --workspace
        }
        Invoke-Step "Frontend typecheck (bun run typecheck)" {
            bun run typecheck
        }
    }

    Invoke-Step "Build release binary and NSIS installer (bun run tauri build --bundles nsis)" {
        bun run tauri build --bundles nsis
    }

    $standaloneSrc = Join-Path $root "target\release\onyx-launcher.exe"
    $standaloneDst = Join-Path $root "Onyx-Launcher.exe"
    if (-not (Test-Path $standaloneSrc)) {
        throw "Standalone binary not found at $standaloneSrc"
    }
    try {
        Copy-Item -Force $standaloneSrc $standaloneDst
        Write-Host "==> Updated local executable: $standaloneDst" -ForegroundColor Green
    }
    catch {
        Write-Warning "Could not overwrite $standaloneDst (is Onyx-Launcher.exe currently running?). Continuing with release."
    }

    $nsisDir = Join-Path $root "target\release\bundle\nsis"
    $installer = Get-ChildItem -Path $nsisDir -Filter "*_${targetVersion}_*-setup.exe" | Select-Object -First 1
    if (-not $installer) {
        throw "NSIS installer for version $targetVersion not found in $nsisDir"
    }

    $standaloneAssetPath = Join-Path $nsisDir "Onyx-Launcher-x64.exe"
    Copy-Item -Force $standaloneSrc $standaloneAssetPath

    $exeHash = (Get-FileHash -Algorithm SHA256 $standaloneAssetPath).Hash.ToLower()
    $installerHash = (Get-FileHash -Algorithm SHA256 $installer.FullName).Hash.ToLower()
    $sumsPath = Join-Path $nsisDir "SHA256SUMS.txt"
    $ghInstallerName = $installer.Name -replace ' ', '.'
    $sumsContent = "$exeHash  Onyx-Launcher-x64.exe`n$installerHash  $ghInstallerName`n"
    Write-Utf8NoBom -Path $sumsPath -Content $sumsContent
    Write-Host "==> Generated SHA256SUMS.txt (standalone + NSIS)" -ForegroundColor Green

    $dirtyVersionFiles = git status --porcelain Cargo.toml package.json src-tauri/tauri.conf.json src/lib/bindings.ts
    if ($bumped -or -not [string]::IsNullOrWhiteSpace($dirtyVersionFiles)) {
        Invoke-Step "Commit and push version bump v$targetVersion" {
            git add Cargo.toml package.json src-tauri/tauri.conf.json src/lib/bindings.ts
            git commit -m "chore(release): bump version to v$targetVersion"
            if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
            git push origin main
        }
    }

    if ($SkipRelease) {
        Write-Host "`nDone (SkipRelease enabled). Local executable and NSIS installer are ready." -ForegroundColor Green
        return
    }

    $tag = "v$targetVersion"
    $ghArgs = @(
        "release", "create", $tag,
        $standaloneAssetPath,
        $installer.FullName,
        $sumsPath,
        "--title", "Onyx Launcher $tag"
    )
    if ($Prerelease) {
        $ghArgs += "--prerelease"
    }
    if (-not [string]::IsNullOrWhiteSpace($Notes)) {
        $ghArgs += @("--notes", $Notes)
    } else {
        $ghArgs += "--generate-notes"
    }

    Invoke-Step "Publish GitHub Release $tag" {
        & gh @ghArgs
    }

    Write-Host "`nRelease $tag published and local Onyx-Launcher.exe updated." -ForegroundColor Green
}
finally {
    Pop-Location
}
