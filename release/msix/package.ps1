param(
    [Parameter(Mandatory)]
    [string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$executable = Join-Path $root 'src-tauri\target\release\marketlens-companion.exe'
$config = Get-Content -Raw (Join-Path $root 'src-tauri\tauri.conf.json') | ConvertFrom-Json

$sdkBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
$makeAppx = Get-ChildItem (Join-Path $sdkBin '*\x64\makeappx.exe') -File |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
    Select-Object -First 1
if (-not $makeAppx) { throw 'MakeAppx.exe was not found in the Windows SDK.' }

$tempPath = Join-Path ([IO.Path]::GetTempPath()) "companion-msix-$([Guid]::NewGuid())"
$temp = New-Item -ItemType Directory $tempPath
try {
    $stage = New-Item -ItemType Directory (Join-Path $temp.FullName 'stage')
    $assets = New-Item -ItemType Directory (Join-Path $stage.FullName 'Assets')
    Copy-Item -LiteralPath $executable -Destination $stage.FullName

    [xml]$manifest = Get-Content -Raw (Join-Path $PSScriptRoot 'AppxManifest.xml')
    $manifest.Package.Identity.SetAttribute('Version', "$($config.version).0")
    $manifest.Save((Join-Path $stage.FullName 'AppxManifest.xml'))

    Add-Type -AssemblyName System.Drawing
    $icon = [Drawing.Image]::FromFile((Join-Path $root 'src-tauri\icons\128x128.png'))
    try {
        $sizes = @{ StoreLogo = 50; Square150x150Logo = 150; Square44x44Logo = 44 }
        foreach ($asset in $sizes.GetEnumerator()) {
            $image = [Drawing.Bitmap]::new($icon, $asset.Value, $asset.Value)
            try {
                $image.Save(
                    (Join-Path $assets.FullName "$($asset.Key).png"),
                    [Drawing.Imaging.ImageFormat]::Png
                )
            } finally {
                $image.Dispose()
            }
        }
    } finally {
        $icon.Dispose()
    }

    $packageName = "MarketLens-Companion-$($config.version)-x64.msix"
    $package = Join-Path $temp.FullName $packageName
    & $makeAppx.FullName pack /d $stage.FullName /p $package
    $unpacked = Join-Path $temp.FullName 'verify'
    & $makeAppx.FullName unpack /p $package /d $unpacked
    $originalHash = (Get-FileHash -LiteralPath $executable).Hash
    $packagedHash = (Get-FileHash -LiteralPath (Join-Path $unpacked 'marketlens-companion.exe')).Hash
    if ($originalHash -ne $packagedHash) { throw 'The packaged executable differs from the original build.' }

    $destination = New-Item -ItemType Directory -Path $OutputDirectory -Force
    Copy-Item -LiteralPath $package -Destination $destination.FullName
    Write-Host "Verified package executable SHA-256: $packagedHash"
    Write-Host "MSIX SHA-256: $((Get-FileHash -LiteralPath $package).Hash)"
} finally {
    Remove-Item -LiteralPath $temp.FullName -Recurse -Force
}
