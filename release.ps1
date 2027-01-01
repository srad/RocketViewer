#requires -Version 7.2
[CmdletBinding()]
param(
    [ValidateSet('All','Windows','Linux')][string]$Platform = 'All',
    [ValidateSet('All','x64','arm64')][string]$Architecture = 'All',
    [string]$OutputDirectory,
    [string]$Cache = 'D:\CodexBuildCache\RocketViewerV8\playback',
    [string]$Wix = 'wix',
    [string]$Arm64Toolchain,
    [string]$LinuxCaFile,
    [switch]$List
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# Local paths are optional and kept out of Git and the Docker build context.
$settings = Join-Path $PSScriptRoot 'release.local.psd1'
if (Test-Path -LiteralPath $settings) {
    $localSettings = Import-PowerShellDataFile -LiteralPath $settings
    if (!$PSBoundParameters.ContainsKey('Arm64Toolchain')) { $Arm64Toolchain = $localSettings['Arm64Toolchain'] }
    if (!$PSBoundParameters.ContainsKey('LinuxCaFile')) { $LinuxCaFile = $localSettings['LinuxCaFile'] }
}

function Test-WindowsAssets {
    param([string]$Base, [string]$Cpu, [string]$Version)
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $db = $installer.OpenDatabase("$Base.msi", 0)
    try {
        $summary = $db.SummaryInformation(0)
        if ($summary.Property(7) -ne "$Cpu;1033,1031,1036,3082") {throw "Wrong MSI platform or languages for $Base"}
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($summary)
        $view = $db.OpenView('SELECT Property, Value FROM Property')
        $view.Execute()
        $properties = @{}
        while ($record = $view.Fetch()) { $properties[$record.StringData(1)] = $record.StringData(2) }
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        if ($properties.ProductVersion -ne $Version -or $properties.ProductName -ne 'RocketViewer') {throw 'MSI identity mismatch'}
        if ($properties.ARPPRODUCTICON -ne 'RocketViewer.ico') {throw 'Missing Installed Apps icon'}
        if ($properties.WIXUI_EXITDIALOGOPTIONALCHECKBOXTEXT -ne 'Launch RocketViewer' -or
            $properties.ContainsKey('WIXUI_EXITDIALOGOPTIONALCHECKBOX')) {
            throw 'Unexpected launch label or unconditional MSI launch default'
        }
        if ($properties.WIXUI_EXITDIALOGOPTIONALTEXT -notlike '*RocketViewer, then Always.') {
            throw 'Missing default app hint on the finish page'
        }
        $view = $db.OpenView('SELECT Action, Type, Source, Target FROM CustomAction')
        $view.Execute()
        $hasLaunch = $false
        while ($record = $view.Fetch()) {
            if ($record.StringData(1) -eq 'LaunchViewer') {
                $hasLaunch = $record.IntegerData(2) -eq 210 -and
                    $record.StringData(3) -eq 'RocketViewerExe' -and !$record.StringData(4)
            }
        }
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        if (!$hasLaunch) {throw 'Expected asynchronous launch of the installed viewer without arguments'}
        $view = $db.OpenView('SELECT Dialog_, Control_, Event, Argument, Condition FROM ControlEvent')
        $view.Execute()
        $offer = $finish = $false
        while ($record = $view.Fetch()) {
            $event = ($record.StringData(1),$record.StringData(2),$record.StringData(3),$record.StringData(4)) -join '|'
            if ($event -eq 'WelcomeDlg|Next|[WIXUI_EXITDIALOGOPTIONALCHECKBOX]|1') {
                $offer = $record.StringData(5) -match 'NOT Installed AND NOT WIX_UPGRADE_DETECTED'
            }
            if ($event -eq 'ExitDialog|Finish|DoAction|LaunchViewer') {
                $finish = $record.StringData(5) -match 'WIXUI_EXITDIALOGOPTIONALCHECKBOX = 1 AND NOT Installed AND UILevel = 5'
            }
        }
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        if (!$offer -or !$finish) {throw 'Unexpected MSI launch conditions'}
        $view = $db.OpenView("SELECT Value FROM Registry WHERE Name='InstallDir' AND Component_='MainExecutable'")
        $view.Execute()
        if ($view.Fetch().StringData(1) -ne '[INSTALLFOLDER]') {
            throw 'Missing install location that enables default app offers'
        }
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        $view = $db.OpenView('SELECT Shortcut, Directory_, Target, Arguments FROM Shortcut')
        $view.Execute()
        $links = @{}
        while ($record = $view.Fetch()) {
            $links[$record.StringData(1)] = $record.StringData(2),$record.StringData(3),$record.StringData(4) -join '|'
        }
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        if ($links.Launch -ne 'RocketMenu|[INSTALLFOLDER]rocketviewer.exe|' -or
            $links.DesktopLaunch -ne 'DesktopFolder|[INSTALLFOLDER]rocketviewer.exe|' -or
            $links.Uninstall -ne 'RocketMenu|[System64Folder]msiexec.exe|/x [ProductCode]') {
            throw 'Unexpected installer shortcut targets'
        }
        foreach ($lang in 1031,1036,3082) {
            $localized = $installer.OpenDatabase("$Base.msi", 0)
            try {
                $localized.ApplyTransform(":$lang", 0)
                $view = $localized.OpenView("SELECT Value FROM Property WHERE Property='ProductLanguage'")
                $view.Execute()
                if ($view.Fetch().StringData(1) -ne "$lang") {throw "Wrong MSI translation for $lang"}
                $view.Close()
                [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
                foreach ($name in 'WIXUI_EXITDIALOGOPTIONALCHECKBOXTEXT','WIXUI_EXITDIALOGOPTIONALTEXT') {
                    $view = $localized.OpenView("SELECT Value FROM Property WHERE Property='$name'")
                    $view.Execute()
                    $label = $view.Fetch().StringData(1)
                    if ($label -notlike '*RocketViewer*' -or $label -eq $properties[$name]) {
                        throw "Missing $name translation for $lang"
                    }
                    $view.Close()
                    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
                }
            } finally { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($localized) }
        }
        $view = $db.OpenView('SELECT File, FileSize FROM File')
        $view.Execute()
        $sizes = @{}
        while ($record = $view.Fetch()) { $sizes[$record.StringData(1)] = $record.IntegerData(2) }
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        if ($sizes.Count -ne 4) {throw 'Unexpected MSI payload'}
        $view = $db.OpenView('SELECT Cabinet FROM Media')
        $view.Execute()
        if (!$view.Fetch().StringData(1).StartsWith('#')) {throw 'MSI cabinet is not embedded'}
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($db)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($installer)
    }
    $zip = [IO.Compression.ZipFile]::OpenRead("$Base-portable.zip")
    try {
        $payload = @{
            'rocketviewer.exe' = 'RocketViewerExe'
            'libmpv-2.dll' = 'PlaybackRuntime'
            'playback-notice.txt' = 'PlaybackNotice'
            'LICENSE-MIT' = 'RocketViewerLicense'
        }
        foreach ($file in $payload.Keys) {
            $entry = $zip.GetEntry("RocketViewer/$file")
            if (!$entry -or $entry.Length -le 0 -or $entry.Length -ne $sizes[$payload[$file]]) {
                throw "Portable ZIP and MSI payload differ for $file"
            }
        }
        if ($zip.Entries.Count -ne 5 -or !$zip.GetEntry('RocketViewer/RocketViewer.portable')) {
            throw 'Unexpected portable ZIP contents'
        }
    } finally { $zip.Dispose() }
}

# Precompute the full set before building. Publish a directory only after all
# requested packages pass validation. A failed run cannot replace an older one.
$platforms = if ($Platform -eq 'All') { 'linux', 'windows' } else { $Platform.ToLowerInvariant() }
$cpus = if ($Architecture -eq 'All') { 'x64', 'arm64' } else { $Architecture.ToLowerInvariant() }
if (!$OutputDirectory) {
    $OutputDirectory = if ($IsWindows -and (Test-Path 'D:\')) {
        'D:\RocketViewer\Releases'
    } else { Join-Path $PSScriptRoot 'dist' }
}
$root = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
Push-Location $PSScriptRoot
try {
    $metadata = cargo metadata --format-version 1 --no-deps --locked | ConvertFrom-Json
    if ($LASTEXITCODE) {throw 'Cannot determine release version'}
    $version = ($metadata.packages | Where-Object name -eq 'rv-ui-rune').version
    if ($version -notmatch '^\d+\.\d+\.\d+$') {throw "Unsupported installer version $version"}
    $names = foreach ($os in $platforms) {
        foreach ($cpu in $cpus) {
            $prefix = "RocketViewer-$version-$os-$cpu"
            if ($os -eq 'windows') {
                "$prefix.msi"
                "$prefix-portable.zip"
            } else {
                "$prefix.deb"
                "$prefix.rpm"
                "$prefix-portable.tar.gz"
                "$prefix-portable.AppImage"
            }
        }
    }
    if ($List) { $names; 'SHA256SUMS'; return }
    if ($platforms -contains 'windows' -and !$IsWindows) {throw 'Windows packages require a Windows build host. Use -Platform Linux for Linux only.'}
    if ($platforms -contains 'linux') {
        $engine = docker info --format '{{.OSType}}'
        if ($LASTEXITCODE -or $engine -ne 'linux') {throw 'Start Docker with the Linux container engine.'}
        if ($LinuxCaFile) { $LinuxCaFile = (Get-Item -LiteralPath $LinuxCaFile).FullName }
    }
    [void][IO.Directory]::CreateDirectory($root)
    for ($dir = Get-Item -LiteralPath $root; $dir; $dir = $dir.Parent) {
        if ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Use a direct output directory. Windows Installer may block the junction $dir"
        }
    }
    $runId = [Guid]::NewGuid().ToString('N')
    $stage = Join-Path $root ".building-$runId"
    $label = "RocketViewer-$version"
    if ($Platform -ne 'All') { $label += '-' + $Platform.ToLowerInvariant() }
    if ($Architecture -ne 'All') { $label += '-' + $Architecture.ToLowerInvariant() }
    $dest = Join-Path $root $label
    if (Test-Path -LiteralPath $dest) {
        $dest += '-' + (Get-Date -Format yyyyMMdd-HHmmss) + '-' + $runId.Substring(0,6)
    }
    [void][IO.Directory]::CreateDirectory($stage)
    foreach ($os in $platforms) {
        foreach ($cpu in $cpus) {
            Write-Host "Building RocketViewer $version for $os $cpu"
            if ($os -eq 'linux') {
                $build = @('buildx','build','--platform','linux/amd64','-f','packaging/linux/Dockerfile',
                    '--build-arg',"RV_VERSION=$version",'--build-arg',"RV_ARCH=$cpu",
                    '--output',"type=local,dest=$stage")
                if ($LinuxCaFile) { $build += @('--secret',"id=extra_ca,src=$LinuxCaFile") }
                docker @build .
                if ($LASTEXITCODE) {throw "Linux $cpu Docker build failed"}
            } else {
                $build = @('-NoProfile','-NonInteractive','-File','packaging/windows/build.ps1',
                    '-Architecture',$cpu,'-StageDirectory',$stage,'-Cache',$Cache,'-Wix',$Wix)
                if ($Arm64Toolchain -and $cpu -eq 'arm64') { $build += @('-Arm64Toolchain',$Arm64Toolchain) }
                pwsh @build
                if ($LASTEXITCODE) {throw "Windows $cpu build failed"}
                Test-WindowsAssets -Base (Join-Path $stage "RocketViewer-$version-windows-$cpu") -Cpu $cpu -Version $version
            }
        }
    }
    $files = @(Get-ChildItem -LiteralPath $stage -Force)
    if ($files.Count -ne $names.Count) {throw "Unexpected file count in $stage"}
    $checksums = foreach ($file in ($files | Sort-Object Name)) {
        if ($file.PSIsContainer -or $file.Length -le 0 -or $file.Name -cnotin $names) {throw "Unexpected artifact $file"}
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $($file.Name)"
    }
    [IO.File]::WriteAllText((Join-Path $stage 'SHA256SUMS'), ($checksums -join "`n") + "`n")
    # Windows file scanners may briefly hold newly written archives open.
    for ($attempt=0; ; $attempt++) {
        try {
            [IO.Directory]::Move($stage, $dest)
            break
        } catch [UnauthorizedAccessException], [IO.IOException] {
            if ($attempt -ge 5 -or (Test-Path -LiteralPath $dest)) {throw}
            Start-Sleep -Milliseconds 500
        }
    }
    Write-Host "Verified $($names.Count) release assets and SHA256SUMS"
    Write-Output $dest
} finally {
    Pop-Location
}
