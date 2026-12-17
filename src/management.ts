import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, readFileSync, rmSync, unlinkSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { invoke, sockets } from './core/transport.js'
import { macOS, platformName, windows } from './core/platform.js'
import { powershell, removeLauncher, updateUserPath } from './windows.js'
import { Method, entrypoint, formula, linkedTo, localBin, method, packageInfo, pkg, releaseLauncher,
  releaseRoot, root, skills, skillFile, skillSource, versionFile, versionId } from './distribution.js'
import { Cmd, State, type Result } from './modules/code/contracts.js'
import { javaVersion, runtimeJdk } from './modules/code/providers/build.js'
import { Binaries, InstallPath, jdtHome, jdtMinimum, managedJdk, Releases } from './modules/code/providers/jvm-config.js'
import { install } from './install.js'

export const Management = { doctor: 'doctor', update: 'update', uninstall: 'uninstall' } as const
export type Management = typeof Management[keyof typeof Management]
export interface Check { name: string, ok: boolean, detail: string }
export interface ManagementResult {
  command: Management
  method: Method
  version: string
  checks?: Check[]
}

const npmPrefix = resolve(root, windows ? '../../..' : '../../../..')
const npm = windows ? process.execPath : 'npm'
const npmArgs = windows ? [join(dirname(process.execPath), 'node_modules/npm/bin/npm-cli.js')] : []
const nodeMinimum = pkg.engines.node.slice('>='.length).split('.').map(Number)
const cliInstalled = () => existsSync(versionFile) && readFileSync(versionFile, 'utf8') === versionId

export function activate() {
  if (method() !== Method.source && !cliInstalled()) install()
}

function doctor(): Check[] {
  const java = runtimeJdk()
  const version = existsSync(join(java, 'release')) ? javaVersion(java) : ''
  const git = spawnSync('git', ['--version'], { encoding: 'utf8' })
  const [major, minor] = process.versions.node.split('.').map(Number)
  return [
    { name: platformName, ok: macOS || windows && process.arch === 'x64', detail: process.arch },
    { name: 'Node.js', ok: major > nodeMinimum[0] || major === nodeMinimum[0] && minor >= nodeMinimum[1], detail: process.version },
    { name: 'Git', ok: git.status === 0, detail: git.stdout?.trim() || 'git' },
    { name: 'JDK', ok: Number.parseInt(version) >= jdtMinimum && existsSync(join(java, Binaries.java)), detail: [version, java].join(' ') },
    { name: 'JDT LS', ok: existsSync(Binaries.jdt), detail: Releases.jdt },
    { name: 'Lombok', ok: existsSync(Binaries.lombok), detail: Releases.lombok },
    { name: 'kotlin-analyzer', ok: existsSync(Binaries.kotlin), detail: Releases.kotlin },
    ...skills.map(path => ({ name: 'Skill', ok: linkedTo(path, skillSource) && existsSync(join(path, skillFile)), detail: path }))
  ]
}

export async function manage(command: Management): Promise<ManagementResult> {
  const channel = method()
  const report = { command, method: channel, version: pkg.version }
  if (command === Management.doctor) return { ...report, checks: doctor() }

  const stop = { command: Cmd.stop, input: {} }
  const stopped = await Promise.all(sockets().map(path => invoke<Result>('', stop, false, path)))
  for (const result of stopped) {
    if (result && result.status !== State.ok) throw new Error(result.problems?.[0].message)
  }
  const run = (program: string, ...args: string[]) => execFileSync(program, args,
    { cwd: channel === Method.source ? root : process.cwd(), stdio: ['inherit', process.stderr, process.stderr] })
  switch (command) {
    case Management.update: {
      let updated = root
      switch (channel) {
        case Method.source:
          run('git', 'pull', '--ff-only')
          run(npm, ...npmArgs, 'ci', '--ignore-scripts')
          run(npm, ...npmArgs, 'run', 'build')
          run(npm, ...npmArgs, 'run', 'setup')
          break
        case Method.release:
          if (windows) run(powershell, '-NoProfile', '-NonInteractive', '-Command', readFileSync(join(root, 'install.ps1'), 'utf8'))
          else run('/bin/bash', join(root, 'install.sh'))
          break
        case Method.npm:
          run(npm, ...npmArgs, 'install', '--global', '--prefix', npmPrefix, pkg.name + '@latest')
          break
        case Method.brew: {
          run('brew', 'upgrade', formula)
          const prefix = execFileSync('brew', ['--prefix', formula], { encoding: 'utf8' }).trim()
          updated = join(prefix, 'libexec')
          run(join(prefix, 'bin/il'), Management.doctor)
          break
        }
      }
      return { ...report, version: packageInfo(updated).version }
    }
    case Management.uninstall: {
      const active = cliInstalled()
      for (const target of skills) if (linkedTo(target, skillSource)) unlinkSync(target)
      if (linkedTo(localBin, entrypoint) || linkedTo(localBin, releaseLauncher)) {
        if (windows) {
          updateUserPath(false)
          removeLauncher(channel === Method.release ? releaseRoot : undefined)
        } else unlinkSync(localBin)
      }
      switch (channel) {
        case Method.source: break
        case Method.npm: run(npm, ...npmArgs, 'uninstall', '--global', '--prefix', npmPrefix, pkg.name); break
        case Method.brew: run('brew', 'uninstall', formula); break
        case Method.release:
          if (!windows) {
            rmSync(releaseRoot, { recursive: true })
            rmSync(join(InstallPath, 'node'), { recursive: true, force: true })
          }
          break
      }
      if (active) {
        for (const path of [jdtHome, Binaries.lombok, dirname(Binaries.kotlin), managedJdk, versionFile]) {
          rmSync(path, { recursive: true, force: true })
        }
      }
      return report
    }
  }
}
