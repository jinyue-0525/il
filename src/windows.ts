import { execFileSync, spawn } from 'node:child_process'
import { join } from 'node:path'
import { binDirectory, dataDirectory } from './core/platform.js'

export const powershell = 'powershell.exe'
export const windowsNode = join(dataDirectory, 'node/node.exe')
const powershellArgs = ['-NoProfile', '-NonInteractive', '-Command']

export function updateUserPath(install: boolean) {
  const script = `
    $ErrorActionPreference = 'Stop'
    $path = [Environment]::GetEnvironmentVariable('Path','User')
    $entries = @($path -split ';' | Where-Object { $_ -and $_ -ne $env:IL_BIN })
    if ($env:IL_ADD_PATH -eq '1') { $entries = @($env:IL_BIN) + $entries }
    [Environment]::SetEnvironmentVariable('Path',($entries -join ';'),'User')
  `
  execFileSync(powershell, [...powershellArgs, script], {
    windowsHide: true, env: { ...process.env, IL_BIN: binDirectory, IL_ADD_PATH: String(Number(install)) }
  })
}

export function removeRuntime() {
  // Windows keeps the current node.exe locked until this CLI exits.
  const script = `
    Wait-Process -Id $env:IL_PID -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $env:IL_NODE
  `
  spawn(powershell, [...powershellArgs, script], {
    detached: true, windowsHide: true, stdio: 'ignore',
    env: { ...process.env, IL_PID: String(process.pid), IL_NODE: windowsNode }
  }).unref()
}
