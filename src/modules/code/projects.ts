import { execFileSync } from 'node:child_process'
import { existsSync, globSync, realpathSync, statSync } from 'node:fs'
import { basename, extname, isAbsolute, join, resolve } from 'node:path'
import { pathKey } from '../../core/platform.js'
import { config as settings, cache, fingerprint, ancestors, GitDirectory } from '../../core/workspace.js'
import { messages } from '../../messages.js'
import { standard, type Project, type ServerConfig } from './provider.js'
import { defaults, jdtls, analyzer } from './providers/open.js'
import { Engines, Languages } from './providers/jvm-config.js'
import { jvmAdapter } from './providers/jvm.js'
import { languages, WebEngine } from './languages.js'
import { vue } from './providers/vue.js'
import { typescript } from './providers/typescript.js'

interface Config {
  jetbrains?: boolean
  servers?: (Partial<ServerConfig> & { id: string })[]
  disabled?: string[]
  idleSeconds?: number
  autoInstall?: boolean
}

const config: Config = settings
export const idleSeconds = config.idleSeconds ?? 15 * 60
export const gitBufferBytes = 64 * 1024 * 1024
const optional = config.jetbrains === true ? await import('./providers/jetbrains.js') : undefined
const builtins = [...(optional ? [optional.jvm] : defaults), ...languages]
const configured = new Map(builtins.map(s => [s.id, s]))
for (const override of config.servers ?? []) {
  const { id } = override
  if (optional && defaults.some(s => s.id === id) || id === Engines.idea && !optional) continue
  const server = { ...configured.get(id), ...override }
  if (!server.command || !server.languages || !server.markers) throw new Error(messages.invalidConfig + ' ' + id)
  if (override.command && !override.package) delete server.package
  configured.set(id, { ...server, command: server.command, languages: server.languages, markers: server.markers })
}
export const servers = [...configured.values()].filter(s => !config.disabled?.includes(s.id))
  .map(s => ({ ...s, autoInstall: s.autoInstall ?? config.autoInstall ?? true }))
if (config.disabled?.includes(WebEngine.vue)) {
  const ts = servers.find(s => s.id === WebEngine.typescript)
  if (ts) delete ts.languages.vue
}
const standardJvm = { ...standard, ...jvmAdapter }
export function provider(server: ServerConfig) {
  if (server.id === Engines.java) return jdtls
  if (server.id === Engines.kotlin) return analyzer
  if (server.id === Engines.idea && optional) return optional.jetbrains
  if (server.id === WebEngine.vue) return vue
  if (server.id === WebEngine.typescript) return typescript
  if (Object.values(server.languages).every(lang => lang === Languages.java || lang === Languages.kt)) return standardJvm
  return standard
}
export const language = (server: ServerConfig, file: string) =>
  server.filenames?.[basename(file)] ?? server.languages[extname(file).slice(1)]

export const isVirtual = (file: string) => !isAbsolute(file) && file.includes(':/')

export function workspaceRoot(cwd: string) {
  const dirs = ancestors(cwd)
  return dirs.find(dir => existsSync(join(dir, GitDirectory))) ??
    dirs.find(dir => servers.some(s => s.markers.length && globSync(s.markers, { cwd: dir }).length)) ?? dirs[0]
}

export function project(root: string, server: ServerConfig): Project {
  const key = fingerprint(pathKey(root) + '\0' + server.id)
  return { root, server, key, cache: join(cache, key), idleSeconds }
}

export function resolveFile(cwd: string, file: string) {
  if (isVirtual(file)) return file
  for (const dir of ancestors(cwd)) {
    const path = resolve(dir, file)
    if (existsSync(path)) return realpathSync(path)
  }
  throw new Error(messages.noFile + ' ' + file)
}

export function changedFiles(cwd: string) {
  const git = (...args: string[]) => execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: gitBufferBytes })
  const top = realpathSync(git('rev-parse', '--show-toplevel').trimEnd())
  const tracked = git('-C', top, 'diff', '--cached', '--name-only', '-z')
  const others = git('-C', top, 'ls-files', '--modified', '--others', '--exclude-standard', '-z')
  return [...new Set((tracked + others).split('\0').filter(Boolean))]
    .map(file => join(top, file))
    .filter(file => statSync(file, { throwIfNoEntry: false })?.isFile())
}
