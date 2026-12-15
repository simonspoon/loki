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
    # Read/write the raw registry value: the [Environment] API expands %VARS% and
    # writes back REG_SZ, which would clobber unexpanded entries and the value kind.
    $trimmed = $installDir.TrimEnd('\')
    $onUserPath = $false
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
        $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        foreach ($e in ($raw.Split(';') | Where-Object { $_ })) {
            $expanded = [Environment]::ExpandEnvironmentVariables($e)
            if (($e.TrimEnd('\') -ieq $trimmed) -or ($expanded.TrimEnd('\') -ieq $trimmed)) { $onUserPath = $true }
        }
        if (-not $onUserPath) {
            if ($raw -and -not $raw.EndsWith(';')) { $raw = "$raw;" }
            $newPath = "$raw$installDir"
            $key.SetValue('Path', $newPath, [Microsoft.Win32.RegistryValueKind]::ExpandString)
            Write-Host "Added $installDir to your user PATH."
        }
    } finally {
        $key.Close()
    }
    if (-not $onUserPath) {
        # A direct registry write does not notify Explorer; broadcast WM_SETTINGCHANGE.
        try {
            if (-not ('LokiInstall.NativeMethods' -as [type])) {
                Add-Type -Namespace LokiInstall -Name NativeMethods -MemberDefinition '[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true, CharSet = System.Runtime.InteropServices.CharSet.Auto)] public static extern System.IntPtr SendMessageTimeout(System.IntPtr hWnd, uint Msg, System.UIntPtr wParam, string lParam, uint fuFlags, uint uTimeout, out System.UIntPtr lpdwResult);'
            }
            $res = [UIntPtr]::Zero
            [void][LokiInstall.NativeMethods]::SendMessageTimeout([IntPtr]0xffff, 0x1A, [UIntPtr]::Zero, 'Environment', 0x2, 5000, [ref]$res)
        } catch {
            Write-Host "Note: could not broadcast the environment change: $($_.Exception.Message)"
        }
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
