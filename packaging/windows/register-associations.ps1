#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Registers or unregisters RocketViewer Windows 11 Default Apps & HKCU file associations.
#>
param(
    [string]$ExePath = "$PSScriptRoot\..\..\target\release\rocketviewer.exe",
    [switch]$Unregister
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$ProgId = "RocketViewer.Image"
$Extensions = @(
    ".png", ".apng",
    ".jpg", ".jpeg", ".jpe", ".jfif",
    ".webp", ".gif",
    ".bmp", ".dib",
    ".tif", ".tiff",
    ".tga", ".qoi",
    ".ico", ".cur",
    ".hdr",
    ".ppm", ".pgm", ".pbm", ".pnm",
    ".svg",
    ".dng", ".cr2", ".cr3", ".nef", ".arw", ".raf", ".orf", ".rw2",
    ".mp4", ".mkv", ".webm", ".mov", ".avi"
)

if ($Unregister) {
    foreach ($ext in $Extensions) {
        Remove-ItemProperty -Path "HKCU:\Software\Classes\$ext\OpenWithProgids" -Name $ProgId -ErrorAction SilentlyContinue
    }
    Remove-Item -Path "HKCU:\Software\Classes\$ProgId" -Recurse -ErrorAction SilentlyContinue
    Remove-Item -Path "HKCU:\Software\RocketViewer" -Recurse -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name "RocketViewer" -ErrorAction SilentlyContinue
    Write-Host "RocketViewer file associations removed." -ForegroundColor Yellow
    exit 0
}

$ResolvedExe = (Resolve-Path $ExePath).Path
New-Item -Path "HKCU:\Software\Classes\$ProgId\DefaultIcon" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\$ProgId" -Name "(Default)" -Value "RocketViewer Media File"
Set-ItemProperty -Path "HKCU:\Software\Classes\$ProgId\DefaultIcon" -Name "(Default)" -Value "`"$ResolvedExe`",0"
New-Item -Path "HKCU:\Software\Classes\$ProgId\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\Classes\$ProgId\shell\open\command" -Name "(Default)" -Value "`"$ResolvedExe`" `"%1`""

New-Item -Path "HKCU:\Software\RocketViewer\Capabilities\FileAssociations" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\RocketViewer\Capabilities" -Name "ApplicationName" -Value "RocketViewer"
Set-ItemProperty -Path "HKCU:\Software\RocketViewer\Capabilities" -Name "ApplicationDescription" -Value "Blazing-fast GPU-accelerated image viewer and non-destructive editor"

foreach ($ext in $Extensions) {
    Set-ItemProperty -Path "HKCU:\Software\RocketViewer\Capabilities\FileAssociations" -Name $ext -Value $ProgId
    New-Item -Path "HKCU:\Software\Classes\$ext\OpenWithProgids" -Force | Out-Null
    Set-ItemProperty -Path "HKCU:\Software\Classes\$ext\OpenWithProgids" -Name $ProgId -Value ""
}

New-Item -Path "HKCU:\Software\RegisteredApplications" -Force | Out-Null
Set-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name "RocketViewer" -Value "Software\RocketViewer\Capabilities"

Write-Host "Registered RocketViewer in Windows 11 Default Apps ($ResolvedExe)." -ForegroundColor Green
