# Installs the latest release of Portreeve on Windows.
#
#   irm https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.ps1 | iex
#
# Puts portreeve.exe in %LOCALAPPDATA%\Programs\Portreeve and adds it to the Start menu.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$base = 'https://github.com/mVabo/Portreeve/releases/latest/download'
$name = 'portreeve-windows-x86_64'
$tmp = Join-Path ([IO.Path]::GetTempPath()) "portreeve-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $tmp | Out-Null
try {
    Write-Host "Downloading $name.zip..."
    Invoke-WebRequest "$base/$name.zip" -OutFile "$tmp\$name.zip" -UseBasicParsing
    Invoke-WebRequest "$base/SHA256SUMS" -OutFile "$tmp\SHA256SUMS" -UseBasicParsing

    # Check the download against the release's list of checksums.
    $want = foreach ($line in Get-Content "$tmp\SHA256SUMS") {
        $hash, $file = $line -split '\s+', 2
        if ($file -eq "$name.zip") { $hash }
    }
    $have = (Get-FileHash "$tmp\$name.zip" -Algorithm SHA256).Hash
    if (-not $want -or $want -ne $have) {
        throw 'The download does not match its checksum; nothing was installed.'
    }

    Expand-Archive "$tmp\$name.zip" -DestinationPath $tmp
    $dest = Join-Path $env:LOCALAPPDATA 'Programs\Portreeve'
    New-Item -ItemType Directory -Path $dest -Force | Out-Null
    Copy-Item "$tmp\$name\portreeve.exe" $dest -Force

    $menu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut("$menu\Portreeve.lnk")
    $shortcut.TargetPath = "$dest\portreeve.exe"
    $shortcut.Save()
    Write-Host "Installed $dest\portreeve.exe. Start it from the Start menu."
} finally {
    Remove-Item -Recurse -Force $tmp
}
