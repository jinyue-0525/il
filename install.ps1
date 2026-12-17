# Windows PowerShell 5.1 and PowerShell 7
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $store = Join-Path $env:LOCALAPPDATA 'il'
    $cli = Join-Path $store 'cli'
    $executable = Join-Path $cli 'il.exe'
    $managed = Join-Path $cli '.il-release'
    $repo = 'jinyue-0525/il'
    $base = "https://github.com/$repo/releases"
    $release = "$base/latest/download"
    $marker = 'il-native-version.txt'
    $platform = 'win32-x64'
    $mainMarker = Join-Path $cli '.il-main'
    $main = $env:IL_CHANNEL -eq 'main' -or (-not $env:IL_CHANNEL -and (Test-Path -LiteralPath $mainMarker))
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
        if ($main -and -not $env:IL_RELEASE_DIR) {
            $api = "https://api.github.com/repos/$repo/actions"
            $runs = Invoke-RestMethod -Uri "$api/workflows/release.yml/runs?branch=main&event=workflow_dispatch&status=success&per_page=1"
            if (-not $runs.workflow_runs) { throw 'No successful native build on main' }
            $run = $runs.workflow_runs[0].id
            $assets = Invoke-RestMethod -Uri "$api/runs/$run/artifacts?name=$platform"
            $asset = $assets.artifacts | Select-Object -First 1
            if ($asset.expired -or $asset.digest -notlike 'sha256:*') {
                throw "No current verified $platform artifact for build $run"
            }
            $archive = 'native.zip'
            $bundle = Join-Path $work $archive
            $digest = $asset.digest.Split(':')[1]
            $github = Get-Command gh.exe -CommandType Application -ErrorAction SilentlyContinue
            if ($github) { & $github.Source auth status --hostname github.com *> $null }
            if ($github -and $LASTEXITCODE -eq 0) {
                # Windows PowerShell 5.1 converts native stdout to text. Copy the ZIP bytes directly.
                $process = New-Object Diagnostics.Process
                $process.StartInfo.FileName = $github.Source
                $process.StartInfo.Arguments = "api --hostname github.com repos/$repo/actions/artifacts/$($asset.id)/zip"
                $process.StartInfo.UseShellExecute = $false
                $process.StartInfo.RedirectStandardOutput = $true
                $stream = [IO.File]::Create($bundle)
                try {
                    $process.Start() | Out-Null
                    $process.StandardOutput.BaseStream.CopyTo($stream)
                    $process.WaitForExit()
                    if ($process.ExitCode) { throw "GitHub artifact download failed for build $run" }
                } finally {
                    $stream.Dispose()
                    $process.Dispose()
                }
            } else {
                Invoke-WebRequest -UseBasicParsing -Uri "https://nightly.link/$repo/actions/artifacts/$($asset.id).zip" -OutFile $bundle
            }
        } else {
            try {
                Get-IlReleaseAsset $marker
            } catch {
                throw "Native il release metadata unavailable. The legacy Node.js release cannot be installed by this installer. $_"
            }
            $version = (Get-Content -LiteralPath (Join-Path $work $marker) -Raw).Trim()
            $release = "$base/download/v$version"
            $archive = "il-$platform.tar.gz"
            Get-IlReleaseAsset $archive
            Get-IlReleaseAsset "$archive.sha256"
            $bundle = Join-Path $work $archive
            $digest = (Get-Content -LiteralPath "$bundle.sha256" -Raw).Split(' ')[0]
        }
        $sha256 = [Security.Cryptography.SHA256]::Create()
        $stream = [IO.File]::OpenRead($bundle)
        try {
            $actual = [BitConverter]::ToString($sha256.ComputeHash($stream)).Replace('-', '')
        } finally {
            $stream.Dispose()
            $sha256.Dispose()
        }
        if ($actual -ne $digest) {
            throw "SHA-256 mismatch for $archive"
        }
        & "$env:SystemRoot\System32\tar.exe" -xf $bundle -C $work il.exe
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
        if ($main) {
            New-Item -ItemType File -Path $mainMarker -Force | Out-Null
        } elseif (Test-Path -LiteralPath $mainMarker) {
            Remove-Item -LiteralPath $mainMarker
        }
        $env:Path = "$cli;" + $env:Path
    } finally {
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
