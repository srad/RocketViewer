[CmdletBinding()]
param(
    [string]$Wix = "wix",
    [string]$Cache = "D:\CodexBuildCache\RocketViewerV8\playback",
    [ValidateSet('x64','arm64')][string]$Architecture = 'x64',
    [string]$StageDirectory,
    [string]$Arm64Toolchain,
    [switch]$ShowInstallerPath
)
$ErrorActionPreference = 'Stop'

# Windows Installer can reject a junction anywhere in the MSI path (event 32).
# Resolve-Path normalizes the spelling but leaves NTFS junctions in place.
function Resolve-RocketViewerDirectory {
    param([Parameter(Mandatory)][string]$Path, [int]$Links = 0)
    if ($Links -gt 32) {throw "Too many directory links under $Path"}
    $root = [System.IO.Path]::GetPathRoot($Path)
    $current = $root
    foreach ($part in $Path.Substring($root.Length).Split('\', [StringSplitOptions]::RemoveEmptyEntries)) {
        $current = Join-Path $current $part
        $item = Get-Item -LiteralPath $current -Force
        if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
            $destination = [string]($item.Target | Select-Object -First 1)
            if (!$destination) {throw "Cannot determine the physical directory for $current"}
            if (![System.IO.Path]::IsPathRooted($destination)) {
                $destination = Join-Path $item.Parent.FullName $destination
            }
            $current = Resolve-RocketViewerDirectory -Path ([System.IO.Path]::GetFullPath($destination)) -Links ($Links + 1)
        }
    }
    return $current
}

function Assert-RocketViewerMachine([string]$Path, [int]$Machine) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        $reader.BaseStream.Position = 60
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $Machine) {
            throw "Unexpected PE architecture for $Path"
        }
    } finally { $reader.Dispose() }
}

$Architecture = $Architecture.ToLowerInvariant()
$arm = $Architecture -eq 'arm64'
$triple = if ($arm) { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
$machine = if ($arm) { 0xaa64 } else { 0x8664 }
$guid = if ($arm) { '32358D04-EDAF-4CB0-B5AA-9B9E0410595C' } else { '129B4736-2096-4146-923D-1A81F06B5424' }
$expected = if ($arm) { '36581BC79D5AEE5F27823C5A2E35F4D44046C0C25440674D1D60376A425858E6' } else { '38ACD030006062830D792A958C5F2ADC293FA965996797980EC73D9610C309F4' }
$flagsKey = 'CARGO_TARGET_' + $triple.ToUpperInvariant().Replace('-', '_') + '_RUSTFLAGS'
$savedFlags = [Environment]::GetEnvironmentVariable($flagsKey)
$savedEnvironment = @{}
foreach ($key in 'CC_aarch64_pc_windows_msvc','AR_aarch64_pc_windows_msvc','CARGO_TARGET_AARCH64_PC_WINDOWS_MSVC_LINKER','INCLUDE','LIB') {
    $savedEnvironment[$key] = [Environment]::GetEnvironmentVariable($key)
}
Push-Location (Join-Path $PSScriptRoot '..\..')
try {
    $metadata = cargo metadata --locked --format-version 1 --no-deps | ConvertFrom-Json
    $target = $metadata.target_directory
    if ($LASTEXITCODE -or !$target) {throw 'Could not locate build directory'}
    $version = ($metadata.packages | Where-Object name -eq 'rv-ui-rune').version
    if ($version -notmatch '^\d+\.\d+\.\d+$') {throw 'Expected a numeric major.minor.patch version'}
    $release = Join-Path $target "$triple\release"
    if ($ShowInstallerPath) {
        if (!$arm -and !(Test-Path -LiteralPath (Join-Path $release 'RocketViewer.msi'))) {
            $release = Join-Path $target 'release'
        }
        $msi = Join-Path (Resolve-RocketViewerDirectory -Path $release) 'RocketViewer.msi'
        return (Get-Item -LiteralPath $msi).FullName
    }
    $package = Join-Path $Cache 'mpv.nupkg'
    New-Item -ItemType Directory -Force -Path $Cache | Out-Null
    if (!(Test-Path -LiteralPath $package)) {
        Invoke-WebRequest -Uri 'https://api.nuget.org/v3-flatcontainer/endpne.libmpv.windows/0.41.0/endpne.libmpv.windows.0.41.0.nupkg' -OutFile $package
    }
    if ((Get-FileHash -LiteralPath $package).Hash -ne '99811FA17D8D14C64C5F35A230D8F77FAAB63AAA85097F67D272F781E677C252') {
        throw 'Unexpected playback package hash'
    }
    tar -xf $package -C $Cache "build/$Architecture/libmpv-2.dll"
    if ($LASTEXITCODE) {throw 'Could not extract libmpv'}
    $dll = Join-Path $Cache "build\$Architecture\libmpv-2.dll"
    if ((Get-FileHash -LiteralPath $dll).Hash -ne $expected) {
        throw 'Unexpected playback runtime hash'
    }
    Assert-RocketViewerMachine -Path $dll -Machine $machine
    if ($Wix -eq 'wix' -and !(Get-Command wix -ErrorAction SilentlyContinue)) {
        $Wix = Join-Path $Cache 'tools\wix.exe'
        if (!(Test-Path -LiteralPath $Wix)) {throw 'Install WiX 4 or pass -Wix with the path to wix.exe'}
    }
    $flags = '-Ctarget-feature=+crt-static'
    if ($arm -and $Arm64Toolchain) {
        # Optional isolated, matching Rust std and MSVC toolset on an x64 build host.
        $tools = Get-Item -Path "$Arm64Toolchain\Contents\VC\Tools\MSVC\*" | Select-Object -First 1
        $sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\Lib" -Directory | Where-Object { Test-Path "$($_.FullName)\um\arm64\kernel32.lib" } | Sort-Object Name -Descending | Select-Object -First 1
        $includes = Get-Item "C:\Program Files\Microsoft Visual Studio\*\*\VC\Tools\MSVC\$($tools.Name)\include" | Select-Object -First 1
        $compiler = "$($tools.FullName)\bin\Hostx64\arm64"
        $rustVersion = (rustc --version).Split(' ')[1]
        $sysroot = "$Arm64Toolchain\rust-std-$rustVersion-$triple\rust-std-$triple"
        if (!$sdk -or !$includes -or !(Test-Path "$sysroot\lib\rustlib\$triple") -or !(Test-Path "$compiler\cl.exe")) {
            throw 'Isolated ARM64 tools do not match installed Rust, MSVC headers or Windows SDK'
        }
        $sdkInclude = Join-Path $sdk.Parent.Parent.FullName "Include\$($sdk.Name)"
        $env:CC_aarch64_pc_windows_msvc = "$compiler\cl.exe"
        $env:AR_aarch64_pc_windows_msvc = "$compiler\lib.exe"
        $env:CARGO_TARGET_AARCH64_PC_WINDOWS_MSVC_LINKER = "$compiler\link.exe"
        $env:INCLUDE = "$($includes.FullName);$sdkInclude\ucrt;$sdkInclude\um;$sdkInclude\shared"
        $env:LIB = "$($tools.FullName)\lib\arm64;$($sdk.FullName)\um\arm64;$($sdk.FullName)\ucrt\arm64"
        if ($sysroot.Contains(' ')) {throw 'Use an isolated Rust sysroot without spaces'}
        $flags += " --sysroot=$sysroot"
    }
    [Environment]::SetEnvironmentVariable($flagsKey, $flags)
    cargo build --locked --release --target $triple -p rv-ui-rune --bin rocketviewer --features rune-ui
    if ($LASTEXITCODE) {throw 'Desktop build failed'}
    $out = Resolve-RocketViewerDirectory -Path $release
    $msi = Join-Path $out 'RocketViewer.msi'
    $exe = Join-Path $out 'rocketviewer.exe'
    Assert-RocketViewerMachine -Path $exe -Machine $machine
    Copy-Item -LiteralPath $dll -Destination $out -Force
    . (Join-Path $PSScriptRoot 'installer.ps1')
    if ($StageDirectory) {
        $name = "RocketViewer-$version-windows-$Architecture"
        Copy-Item -LiteralPath $msi -Destination (Join-Path $StageDirectory "$name.msi")
        $zip = [IO.Compression.ZipFile]::Open((Join-Path $StageDirectory "$name-portable.zip"), 'Create')
        try {
            foreach ($path in @($exe, $dll, "$PSScriptRoot\playback-notice.txt", "$PSScriptRoot\..\RocketViewer.portable", "$PSScriptRoot\..\..\LICENSE-MIT")) {
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $path, ('RocketViewer/' + [IO.Path]::GetFileName($path)))
            }
        } finally { $zip.Dispose() }
    }
    Write-Host "Open the installer using its direct path"
    (Get-Item -LiteralPath $msi).FullName
} finally {
    [Environment]::SetEnvironmentVariable($flagsKey, $savedFlags)
    foreach ($key in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($key, $savedEnvironment[$key])
    }
    Pop-Location
}
