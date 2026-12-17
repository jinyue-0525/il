import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, readFileSync, rmSync, unlinkSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { invoke, sockets } from './core/transport.js'
import { macOS, platformName, windows } from './core/platform.js'
import { powershell, removeLauncher, updateUserPath } from './windows.js'
import { Method, entrypoint, formula, linkedTo, localBin, method, packageInfo, pkg, releaseLauncher,
  releaseRoot, root, skills, skillFile, skillSource, versionFile, versionId } from './distribution.js'
import { Cmd, State, type Result } from './modules/code/contracts.js'
import { Binaries, InstallPath, jdtHome, managedJdk } from './modules/code/providers/jvm-config.js'
import { messages } from './messages.js'
import { store } from './modules/code/packages/storage.js'
import { install } from './install.js'

export const Management = { servers: 'servers', install: 'install', registry: 'registry', doctor: 'doctor', update: 'update', uninstall: 'uninstall' } as const
export type Management = typeof Management[keyof typeof Management]
export interface Check { name: string, ok: boolean, detail: string }
export interface ManagementResult {
  command: Management
  method: Method
  version: string
  checks?: Check[]
  servers?: ServerInfo[]
  packages?: string[]
}

interface ServerInfo {
  id: string
  version: string
  path: string
  pids: number[]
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
  const git = spawnSync('git', ['--version'], { encoding: 'utf8' })
  const [major, minor] = process.versions.node.split('.').map(Number)
  return [
    { name: platformName, ok: macOS || windows && process.arch === 'x64', detail: process.arch },
    { name: 'Node.js', ok: major > nodeMinimum[0] || major === nodeMinimum[0] && minor >= nodeMinimum[1], detail: process.version },
    { name: 'Git', ok: git.status === 0, detail: git.stdout?.trim() || 'git' },
    ...skills.map(path => ({ name: 'Skill', ok: linkedTo(path, skillSource) && existsSync(join(path, skillFile)), detail: path }))
  ]
}

export async function manage(command: Management, target?: string): Promise<ManagementResult> {
  const channel = method()
  const report = { command, method: channel, version: pkg.version }
  if (command === Management.registry) {
    if (target !== Management.update) throw new Error(messages.packageUsage)
    const { updateRegistry } = await import('./modules/code/packages/index.js')
    return { ...report, packages: await updateRegistry() }
  }
  if (command === Management.install && !target) throw new Error(messages.packageUsage)
  if (command === Management.doctor || command === Management.servers || command === Management.install || target) {
    const { servers, workspaceRoot } = await import('./modules/code/projects.js')
    const { installation, installServer, removeServer } = await import('./modules/code/provision.js')
    if (command === Management.doctor) {
      const { discover } = await import('./modules/code/routing.js')
      const cwd = process.cwd()
      const checks = doctor()
      const root = workspaceRoot(cwd)
      if (root !== process.env.HOME && root !== process.env.USERPROFILE && dirname(root) !== root) {
        const found = await discover(root, cwd)
        if (!found.data) throw new Error(found.problems?.[0]?.message)
        for (const server of servers.filter(s => found.data?.projects.some(p => p.server === s.id))) {
          const pkg = installation(server)
          const detail = pkg ? pkg.version + ' ' + pkg.path : server.autoInstall ? messages.automatic : messages.manual
          checks.push({ name: server.id, ok: Boolean(pkg || server.autoInstall), detail })
        }
      }
      return { ...report, checks }
    }
    const replies = await Promise.all(sockets().map(path => invoke<Result>('', { command: Cmd.status, input: {} }, false, path)))
    const live = replies.flatMap(r => r?.command === Cmd.status ? r.data?.services ?? [] : [])
    if (command === Management.servers) {
      return { ...report, servers: servers.flatMap(server => {
        const pkg = installation(server)
        const pids = live.flatMap(s => s.id === server.id && s.pid ? [s.pid] : [])
        return pkg ? [{ id: server.id, version: pkg.version, path: pkg.path, pids }] : []
      }) }
    }
    const server = servers.find(s => s.id === target)
    if (!server) throw new Error(messages.disabled + ' ' + target)
    if (command === Management.uninstall) {
      if (live.some(s => s.id === server.id)) throw new Error(messages.running + ' ' + target)
      await removeServer(server)
      return { ...report, packages: [server.id] }
    }
    const pkg = await installServer(server, command === Management.update)
    return { ...report, packages: [server.id + '@' + pkg.version] }
  }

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
        for (const path of [store, jdtHome, Binaries.lombok, dirname(Binaries.kotlin), managedJdk, versionFile]) {
          rmSync(path, { recursive: true, force: true })
        }
      }
      return report
    }
  }
}
