# Windows PowerShell 5.1 and PowerShell 7
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

    $store = Join-Path $env:LOCALAPPDATA 'il'
    $destination = Join-Path $store 'cli'
    $bin = Join-Path $store 'bin'
    $runtime = Join-Path $store 'node'
    $node = Join-Path $runtime 'node.exe'
    $sourceUrl = 'https://codeload.github.com/jinyue-0525/il/zip/refs/heads/main'
    $nodeUrl = 'https://nodejs.org/dist/v24.24.0/node-v24.24.0-win-x64.zip'
    $nodeHash = '97cde0e6f2bfc44422cdb37ea507ca06f257b8bd70852ee532d44684e46561fc'
    $tar = Join-Path $env:SystemRoot 'System32\tar.exe'
    $notManaged = 'Existing directory is not managed by il'
    $checksumError = 'Node.js SHA-256 mismatch'
    $installError = 'Failed to install il'
    $requires64 = 'il requires 64-bit Windows'

    if (-not [Environment]::Is64BitOperatingSystem) { throw $requires64 }
    if ((Test-Path -LiteralPath $destination) -and
        -not (Test-Path -LiteralPath (Join-Path $destination '.il-release'))) {
        throw "$notManaged $destination"
    }

    function Invoke-InstallStep($Program, [string[]] $Arguments) {
        & $Program @Arguments
        if ($LASTEXITCODE) { throw "$installError ($Program, exit $LASTEXITCODE)" }
    }

    $work = Join-Path $store ([guid]::NewGuid().ToString('N'))
    $installed = $false
    $previous = Join-Path $work 'previous'
    $bundle = Join-Path $work 'source.zip'
    $staged = Join-Path $work 'il'
    New-Item -ItemType Directory -Path $staged -Force | Out-Null
    try {
        if (-not (Test-Path -LiteralPath $node)) {
            $systemNode = Get-Command node.exe -CommandType Application -ErrorAction SilentlyContinue
            $compatible = "const [major,minor,patch]=process.versions.node.split('.').map(Number); process.arch==='x64' && (major>22 || major===22 && (minor>22 || minor===22 && patch>=2))"
            if ($systemNode -and (Get-Command npm.cmd -ErrorAction SilentlyContinue) -and (& $systemNode.Source -p $compatible) -eq 'true') {
                $node = $systemNode.Source
            } else {
                $download = Join-Path $work 'node.zip'
                Invoke-WebRequest -UseBasicParsing -Uri $nodeUrl -OutFile $download
                if ((Get-FileHash -LiteralPath $download -Algorithm SHA256).Hash -ne $nodeHash) { throw $checksumError }
                New-Item -ItemType Directory -Path $runtime -Force | Out-Null
                Invoke-InstallStep $tar @('-xf', $download, '--strip-components=1', '-C', $runtime)
            }
        }
        $env:Path = (Split-Path $node) + ';' + $env:Path
        Invoke-WebRequest -UseBasicParsing -Uri $sourceUrl -OutFile $bundle
        Invoke-InstallStep $tar @('-xf', $bundle, '--strip-components=1', '-C', $staged)
        Push-Location $staged
        try {
            Invoke-InstallStep 'npm.cmd' @('ci', '--include=dev', '--ignore-scripts', '--no-audit', '--no-fund')
            Invoke-InstallStep 'npm.cmd' @('run', 'build')
            Invoke-InstallStep 'npm.cmd' @('prune', '--omit=dev', '--ignore-scripts', '--no-audit', '--no-fund')
        } finally {
            Pop-Location
        }
        New-Item -ItemType File -Path (Join-Path $staged '.il-release') | Out-Null
        if (Test-Path -LiteralPath $destination) {
            Move-Item -LiteralPath $destination -Destination $previous
        }
        Move-Item -LiteralPath $staged -Destination $destination
        Invoke-InstallStep $node @((Join-Path $destination 'dist\setup.js'))
        $env:Path = "$bin;" + $env:Path
        Invoke-InstallStep (Join-Path $bin 'il.cmd') @('doctor')
        $installed = $true
    } finally {
        if (-not $installed -and (Test-Path -LiteralPath $previous)) {
            if (Test-Path -LiteralPath $destination) { Move-Item -LiteralPath $destination -Destination (Join-Path $work 'failed') }
            Move-Item -LiteralPath $previous -Destination $destination
        }
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
