# Windows PowerShell 5.1 and PowerShell 7
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $store = Join-Path $env:LOCALAPPDATA 'il'
    $cli = Join-Path $store 'cli'
    $executable = Join-Path $cli 'il.exe'
    $managed = Join-Path $cli '.il-release'
    $base = 'https://github.com/jinyue-0525/il/releases'
    $release = "$base/latest/download"
    $marker = 'il-native-version.txt'
    $archive = 'il-win32-x64.tar.gz'
    $token = [guid]::NewGuid().ToString('N')
    $work = Join-Path $store $token
    $previous = Join-Path $cli "il.previous-$token.exe"

    if (-not [Environment]::Is64BitOperatingSystem) { throw 'il requires 64-bit Windows' }
    if ((Test-Path -LiteralPath $cli) -and -not (Test-Path -LiteralPath $managed)) {
        throw "Existing directory is not managed by il: $cli"
    }

    function Get-IlReleaseAsset([string] $Name) {
        $destination = Join-Path $work $Name
        if ($env:IL_RELEASE_DIR) {
            Copy-Item -LiteralPath (Join-Path $env:IL_RELEASE_DIR $Name) -Destination $destination
        } else {
            Invoke-WebRequest -UseBasicParsing -Uri "$release/$Name" -OutFile $destination
        }
    }

    New-Item -ItemType Directory -Path $work -Force | Out-Null
    try {
        try {
            Get-IlReleaseAsset $marker
        } catch {
            throw "Native il release metadata unavailable. The legacy Node.js release cannot be installed by this installer. $_"
        }
        $version = (Get-Content -LiteralPath (Join-Path $work $marker) -Raw).Trim()
        $release = "$base/download/v$version"
        Get-IlReleaseAsset $archive
        Get-IlReleaseAsset "$archive.sha256"
        $bundle = Join-Path $work $archive
        $digest = (Get-Content -LiteralPath "$bundle.sha256" -Raw).Split(' ')[0]
        if ((Get-FileHash -LiteralPath $bundle -Algorithm SHA256).Hash -ne $digest) {
            throw "SHA-256 mismatch for $archive"
        }
        & "$env:SystemRoot\System32\tar.exe" -xzf $bundle -C $work il.exe
        if ($LASTEXITCODE) { throw "Could not extract $archive" }

        New-Item -ItemType Directory -Path $cli -Force | Out-Null
        New-Item -ItemType File -Path $managed -Force | Out-Null
        if (Test-Path -LiteralPath $executable) {
            Move-Item -LiteralPath $executable -Destination $previous
        }
        try {
            Move-Item -LiteralPath (Join-Path $work 'il.exe') -Destination $executable
            & $executable setup --server release
            if ($LASTEXITCODE) { throw "il setup exited with code $LASTEXITCODE" }
        } catch {
            if (Test-Path -LiteralPath $previous) {
                Move-Item -LiteralPath $previous -Destination $executable -Force
            }
            throw
        }
        $env:Path = "$cli;" + $env:Path
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
