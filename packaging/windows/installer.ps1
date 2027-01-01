# Invoked from build.ps1 after Cargo and libmpv have been verified.
$extension = Join-Path $Cache 'ui.nupkg'
if (!(Test-Path -LiteralPath $extension)) {
    Invoke-WebRequest -Uri 'https://api.nuget.org/v3-flatcontainer/wixtoolset.ui.wixext/4.0.6/wixtoolset.ui.wixext.4.0.6.nupkg' -OutFile $extension
}
if ((Get-FileHash -LiteralPath $extension).Hash -ne 'E92C4DDAC5D17F5360291AB856C676E19FD92AF14DAFFB5D5D4B8E1E9C716B47') {
    throw 'Unexpected WiX UI package hash'
}
tar -xf $extension -C $Cache wixext4/WixToolset.UI.wixext.dll
if ($LASTEXITCODE) {throw 'Could not extract WiX UI'}
$assets = (Resolve-Path "$PSScriptRoot\..\..\crates\rv-ui-rune\assets").Path
$work = Join-Path $Cache "obj-$Architecture"
$null = New-Item -ItemType Directory -Force -Path $work
$preRelease = if ($version -eq '0.1.0') { 'yes' } else { 'no' }
$product = [guid]::NewGuid().ToString('B').ToUpperInvariant()

# Use the actual extension lists and fail closed on an unexpected declaration.
$domain = Get-Content -Raw -LiteralPath "$PSScriptRoot\..\..\crates\rv-domain\src\media.rs"
$extensions = foreach ($kind in 'IMAGE','VIDEO') {
    $values = [regex]::Match($domain,("SUPPORTED_{0}_EXTENSIONS:\s*&\[&str\]\s*=\s*&\[([^\]]+)\]" -f $kind)).Groups[1].Value
    if (!$values) {throw "Missing supported $kind extensions"}
    foreach ($match in [regex]::Matches($values,'"([a-z0-9]+)"')) { $match.Groups[1].Value }
}
$locales = [ordered]@{'en-US'=1033; 'de-DE'=1031; 'fr-FR'=1036; 'es-ES'=3082}
$flags = @('build','-arch',$Architecture,'-ext',"$Cache\wixext4\WixToolset.UI.wixext.dll",
    '-d',"ProductCode=$product",'-d',"Version=$version",'-d',"ComponentGuid=$guid",
    '-d',"Assets=$assets",'-d',"Extensions=$($extensions -join ';')",'-d',"PreRelease=$preRelease",
    '-d',"OutputDir=$out",'-d',"SourceDir=$PSScriptRoot",'-intermediateFolder',$work,'-cc',"$work\cab",
    "$PSScriptRoot\RocketViewer.wxs","$PSScriptRoot\Setup.wxs")
$installer = New-Object -ComObject WindowsInstaller.Installer
foreach ($culture in $locales.Keys) {
    $base = $culture -eq 'en-US'
    $file = if ($base) { $msi } else { "$work\$culture.msi" }
    & $Wix @flags -culture $culture.ToLowerInvariant() -loc "$PSScriptRoot\$culture.wxl" -o $file
    if ($LASTEXITCODE) { throw "WiX build failed for $culture" }
    if ($base) { continue }

    # Generate only database differences. All languages share the embedded cabinet.
    $transform = "$work\$culture.mst"
    $original = $installer.OpenDatabase($msi,0)
    $localized = $installer.OpenDatabase($file,0)
    try {
        if (!$localized.GenerateTransform($original,$transform)) {throw "Empty transform for $culture"}
        $localized.CreateTransformSummaryInfo($original,$transform,0,0)
    } finally {
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($localized)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($original)
    }
}
$db = $installer.OpenDatabase($msi,1)
try {
    foreach ($culture in $locales.Keys | Select-Object -Skip 1) {
        $record = $installer.CreateRecord(2)
        $record.StringData(1) = [string]$locales[$culture]
        $record.SetStream(2,"$work\$culture.mst")
        $view = $db.OpenView('INSERT INTO _Storages (Name, Data) VALUES (?, ?)')
        $view.Execute($record)
        $view.Close()
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
        [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($record)
    }
    $summary = $db.SummaryInformation(1)
    $summary.Property(7) = $summary.Property(7).Split(';')[0] + ';' + ($locales.Values -join ',')
    $summary.Persist()
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($summary)
    $db.Commit()
    $view = $db.OpenView('SELECT `Key`, `Name`, `Value` FROM `Registry`')
    $view.Execute()
    $registered = @{}
    while ($row = $view.Fetch()) {
        if ($row.StringData(1) -eq 'Software\RocketViewer\Capabilities\FileAssociations' -and $row.StringData(3) -eq 'RocketViewer.Image') {
            $registered[$row.StringData(2)] = $true
        }
    }
    $view.Close()
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($view)
    if ($registered.Count -ne $extensions.Count) {throw 'Invalid association count'}
    foreach ($ext in $extensions) {
        if (!$registered.ContainsKey(".$ext")) {throw "Missing association for .$ext"}
    }
} finally {
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($db)
    [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($installer)
}
& $Wix msi validate $msi
if ($LASTEXITCODE) {throw 'MSI validation failed'}
