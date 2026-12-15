# Install loki on Windows.
#
#   irm https://raw.githubusercontent.com/simonspoon/loki/main/scripts/install.ps1 | iex
#
# Pin a version with LOKI_VERSION ("v0.6.0" or "0.6.0"):
#
#   $env:LOKI_VERSION = 'v0.6.0'; irm https://raw.githubusercontent.com/simonspoon/loki/main/scripts/install.ps1 | iex
#
# Installs loki.exe to %LOCALAPPDATA%\Programs\loki (re-running upgrades in
# place) and adds that folder to the user PATH. No admin rights needed.
# Works on Windows PowerShell 5.1 and PowerShell 7. Never calls `exit`, so it
# is safe under `iex`.

function Install-Loki {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'   # Invoke-WebRequest is very slow with the progress bar on 5.1

    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $asset = 'loki-windows-amd64.zip'
    $base = 'https://github.com/simonspoon/loki/releases'
    $version = $env:LOKI_VERSION
    if ($version) {
        $version = $version.Trim()
        if ($version -notmatch '^[vV]') { $version = 'v' + $version }
        $url = "$base/download/$version/$asset"
    } else {
        $url = "$base/latest/download/$asset"
    }

    $installDir = Join-Path $env:LOCALAPPDATA 'Programs\loki'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ('loki-install-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tmp | Out-Null

    try {
        $zip = Join-Path $tmp $asset
        Write-Host "Downloading $url"
        try {
            Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing
        } catch {
            throw "Download failed ($url): $($_.Exception.Message)"
        }

        $extract = Join-Path $tmp 'extract'
        Expand-Archive -Path $zip -DestinationPath $extract -Force

        # loki.exe sits at the zip root; search anyway in case the layout changes.
        $exe = Get-ChildItem -Path $extract -Filter 'loki.exe' -Recurse | Select-Object -First 1
        if (-not $exe) { throw "loki.exe not found in $asset" }

        New-Item -ItemType Directory -Path $installDir -Force | Out-Null
        try {
            Copy-Item -Path $exe.FullName -Destination (Join-Path $installDir 'loki.exe') -Force
        } catch {
            throw "Could not write $installDir\loki.exe (is loki running? close it and retry): $($_.Exception.Message)"
        }
    } finally {
        Remove-Item -Path $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }

    # User PATH, only if missing (idempotent).
    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $entries = @()
    if ($userPath) { $entries = $userPath.Split(';') | Where-Object { $_ } }
    $trimmed = $installDir.TrimEnd('\')
    $onUserPath = $false
    foreach ($e in $entries) {
        if ($e.TrimEnd('\') -ieq $trimmed) { $onUserPath = $true }
    }
    if (-not $onUserPath) {
        $newPath = (@($entries) + $installDir) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
        Write-Host "Added $installDir to your user PATH."
    }

    # Current session.
    $sessionHas = $false
    foreach ($e in ($env:Path.Split(';') | Where-Object { $_ })) {
        if ($e.TrimEnd('\') -ieq $trimmed) { $sessionHas = $true }
    }
    if (-not $sessionHas) { $env:Path = "$env:Path;$installDir" }

    $ver = & (Join-Path $installDir 'loki.exe') --version
    Write-Host "Installed: $ver"
    Write-Host "Location:  $installDir\loki.exe"
    if (-not $onUserPath) { Write-Host 'Open a new terminal for other programs to see the updated PATH.' }
}

try {
    Install-Loki
} finally {
    Remove-Item -Path Function:\Install-Loki -ErrorAction SilentlyContinue
}
