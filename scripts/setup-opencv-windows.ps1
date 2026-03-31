$ErrorActionPreference = "Stop"

function Find-FirstExistingDirectory {
    param(
        [string[]]$Candidates
    )

    foreach ($candidate in $Candidates) {
        if ([string]::IsNullOrWhiteSpace($candidate)) {
            continue
        }

        if (Test-Path -LiteralPath $candidate -PathType Container) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
    }

    return $null
}

function Find-LatestSubdirectory {
    param(
        [string]$Root
    )

    if (-not (Test-Path -LiteralPath $Root -PathType Container)) {
        return $null
    }

    $latest = Get-ChildItem -LiteralPath $Root -Directory |
        Sort-Object Name -Descending |
        Select-Object -First 1

    if ($null -eq $latest) {
        return $null
    }

    return $latest.FullName
}

function Join-PathList {
    param(
        [string[]]$Values
    )

    return (($Values | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) -join ",")
}

function Set-ProcessAndGitHubEnvValue {
    param(
        [string]$Name,
        [string]$Value
    )

    if ([string]::IsNullOrWhiteSpace($Value)) {
        throw "Cannot set empty env value for $Name"
    }

    Set-Item -Path "Env:$Name" -Value $Value

    if (-not [string]::IsNullOrWhiteSpace($env:GITHUB_ENV)) {
        "$Name=$Value" | Out-File -FilePath $env:GITHUB_ENV -Encoding utf8 -Append
    }
}

function Add-PathEntry {
    param(
        [string]$Value
    )

    if ([string]::IsNullOrWhiteSpace($Value)) {
        return
    }

    if (-not [string]::IsNullOrWhiteSpace($env:GITHUB_PATH)) {
        $Value | Out-File -FilePath $env:GITHUB_PATH -Encoding utf8 -Append
    }

    if (-not ($env:PATH -split ';' | Where-Object { $_ -eq $Value })) {
        $env:PATH = "$Value;$env:PATH"
    }
}

$openCvBuildRoot = Find-FirstExistingDirectory @(
    $env:OpenCV_DIR,
    $env:OPENCV_DIR,
    "C:\tools\opencv\build",
    "C:\ProgramData\chocolatey\lib\opencv\tools\build"
)

if ($null -eq $openCvBuildRoot) {
    throw "OpenCV build root was not found. Expected Chocolatey OpenCV under C:\tools\opencv\build."
}

$x64Root = Join-Path $openCvBuildRoot "x64"
$includeDir = Join-Path $openCvBuildRoot "include"

if (-not (Test-Path -LiteralPath $includeDir -PathType Container)) {
    throw "OpenCV include directory was not found: $includeDir"
}

$toolchainRoots = @()
if (Test-Path -LiteralPath $x64Root -PathType Container) {
    $toolchainRoots = Get-ChildItem -LiteralPath $x64Root -Directory |
        Where-Object { $_.Name -match '^vc\d+$' } |
        Sort-Object Name -Descending
}

if ($toolchainRoots.Count -eq 0) {
    $fallbackToolchainRoot = Find-LatestSubdirectory $x64Root
    if ($null -eq $fallbackToolchainRoot) {
        throw "OpenCV x64 toolchain directory was not found under $x64Root"
    }
    $toolchainRoots = @(Get-Item -LiteralPath $fallbackToolchainRoot)
}

$libDirs = @()
$binDirs = @()
foreach ($toolchainRoot in $toolchainRoots) {
    $libDir = Join-Path $toolchainRoot.FullName "lib"
    $binDir = Join-Path $toolchainRoot.FullName "bin"

    if (Test-Path -LiteralPath $libDir -PathType Container) {
        $libDirs += (Resolve-Path -LiteralPath $libDir).Path
    }
    if (Test-Path -LiteralPath $binDir -PathType Container) {
        $binDirs += (Resolve-Path -LiteralPath $binDir).Path
    }
}

if ($libDirs.Count -eq 0) {
    throw "No OpenCV lib directories were found under $x64Root"
}
if ($binDirs.Count -eq 0) {
    throw "No OpenCV bin directories were found under $x64Root"
}

$worldLib = $null
foreach ($libDir in $libDirs) {
    $worldLib = Get-ChildItem -LiteralPath $libDir -Filter "opencv_world*.lib" |
        Where-Object { $_.Name -notmatch 'd\.lib$' } |
        Sort-Object Name -Descending |
        Select-Object -First 1
    if ($null -ne $worldLib) {
        break
    }
}

if ($null -eq $worldLib) {
    foreach ($libDir in $libDirs) {
        $worldLib = Get-ChildItem -LiteralPath $libDir -Filter "opencv_world*.lib" |
            Sort-Object Name -Descending |
            Select-Object -First 1
        if ($null -ne $worldLib) {
            break
        }
    }
}

if ($null -eq $worldLib) {
    throw "opencv_world*.lib was not found in $($libDirs -join ', ')"
}

$llvmBin = Find-FirstExistingDirectory @(
    "$env:ProgramFiles\LLVM\bin",
    "$env:ProgramFiles(x86)\LLVM\bin"
)

if ($null -eq $llvmBin) {
    throw "LLVM bin directory was not found after installing Chocolatey llvm."
}

Set-ProcessAndGitHubEnvValue -Name "OpenCV_DIR" -Value $openCvBuildRoot
Set-ProcessAndGitHubEnvValue -Name "OPENCV_LINK_LIBS" -Value $worldLib.BaseName
Set-ProcessAndGitHubEnvValue -Name "OPENCV_LINK_PATHS" -Value (Join-PathList $libDirs)
Set-ProcessAndGitHubEnvValue -Name "OPENCV_INCLUDE_PATHS" -Value $includeDir
Set-ProcessAndGitHubEnvValue -Name "FINDPIC_OPENCV_BIN_DIR" -Value (Join-PathList $binDirs)
Set-ProcessAndGitHubEnvValue -Name "FINDPIC_REQUIRE_OPENCV_RUNTIME" -Value "1"
Set-ProcessAndGitHubEnvValue -Name "LIBCLANG_PATH" -Value $llvmBin
Set-ProcessAndGitHubEnvValue -Name "OPENCV_DISABLE_PROBES" -Value "pkg_config,cmake,vcpkg,vcpkg_cmake"

foreach ($binDir in $binDirs) {
    Add-PathEntry -Value $binDir
}
Add-PathEntry -Value $llvmBin

Write-Host "Configured OpenCV build root: $openCvBuildRoot"
Write-Host "Configured OpenCV lib dirs: $($libDirs -join ', ')"
Write-Host "Configured OpenCV bin dirs: $($binDirs -join ', ')"
Write-Host "Configured OpenCV import lib: $($worldLib.Name)"
Write-Host "Configured LLVM bin dir: $llvmBin"
