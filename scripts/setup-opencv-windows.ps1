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
$toolchainRoot = Find-LatestSubdirectory $x64Root
if ($null -eq $toolchainRoot) {
    throw "OpenCV x64 toolchain directory was not found under $x64Root"
}

$libDir = Join-Path $toolchainRoot "lib"
$binDir = Join-Path $toolchainRoot "bin"
$includeDir = Join-Path $openCvBuildRoot "include"

if (-not (Test-Path -LiteralPath $libDir -PathType Container)) {
    throw "OpenCV lib directory was not found: $libDir"
}
if (-not (Test-Path -LiteralPath $binDir -PathType Container)) {
    throw "OpenCV bin directory was not found: $binDir"
}
if (-not (Test-Path -LiteralPath $includeDir -PathType Container)) {
    throw "OpenCV include directory was not found: $includeDir"
}

$worldLib = Get-ChildItem -LiteralPath $libDir -Filter "opencv_world*.lib" |
    Sort-Object Name -Descending |
    Select-Object -First 1

if ($null -eq $worldLib) {
    throw "opencv_world*.lib was not found in $libDir"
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
Set-ProcessAndGitHubEnvValue -Name "OPENCV_LINK_PATHS" -Value $libDir
Set-ProcessAndGitHubEnvValue -Name "OPENCV_INCLUDE_PATHS" -Value $includeDir
Set-ProcessAndGitHubEnvValue -Name "FINDPIC_OPENCV_BIN_DIR" -Value $binDir
Set-ProcessAndGitHubEnvValue -Name "FINDPIC_REQUIRE_OPENCV_RUNTIME" -Value "1"
Set-ProcessAndGitHubEnvValue -Name "LIBCLANG_PATH" -Value $llvmBin

Add-PathEntry -Value $binDir
Add-PathEntry -Value $llvmBin

Write-Host "Configured OpenCV build root: $openCvBuildRoot"
Write-Host "Configured OpenCV lib dir: $libDir"
Write-Host "Configured OpenCV bin dir: $binDir"
Write-Host "Configured OpenCV import lib: $($worldLib.Name)"
Write-Host "Configured LLVM bin dir: $llvmBin"
