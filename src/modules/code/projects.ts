import { pathKey } from '../../core/platform.js'
import { messages } from '../../messages.js'
import { Engines, Languages } from './providers/jvm-config.js'
import { execFileSync } from 'node:child_process'
import { existsSync, realpathSync, statSync } from 'node:fs'
import { config as settings, cache, fingerprint, ancestors } from '../../core/workspace.js'
import { dirname, extname, isAbsolute, join, resolve } from 'node:path'
import { standard, type Project, type ServerConfig } from './provider.js'
import { defaults, jdtls, analyzer } from './providers/open.js'
import { jvmAdapter } from './providers/jvm.js'

const defaultIdleSeconds = 15 * 60
export const gitBufferBytes = 64 * 1024 * 1024
const config: { jetbrains?: boolean, servers?: ServerConfig[], disabled?: string[], idleSeconds?: number } = settings
const optional = config.jetbrains === true ? await import('./providers/jetbrains.js') : undefined
const configured = new Map<string, ServerConfig>((optional ? [optional.jvm] : defaults).map(s => [s.id, s]))
for (const server of config.servers ?? []) {
  if (optional && defaults.some(s => s.id === server.id)) continue
  if (server.id !== Engines.idea || optional) configured.set(server.id, { ...configured.get(server.id), ...server })
}
export const servers = [...configured.values()].filter(s => !config.disabled?.includes(s.id))
const standardJvm = { ...standard, ...jvmAdapter }
export function provider(server: ServerConfig) {
  if (server.id === Engines.java) return jdtls
  if (server.id === Engines.kotlin) return analyzer
  if (server.id === Engines.idea && optional) return optional.jetbrains
  if (Object.values(server.languages).every(lang => lang === Languages.java || lang === Languages.kt)) return standardJvm
  return standard
}
export const language = (server: ServerConfig, file: string) => server.languages[extname(file).slice(1)]

const isVirtual = (path: string) => !isAbsolute(path) && path.includes(':/')

export function projects(cwd: string, id?: string, file?: string) {
  const virtual = file && isVirtual(file)
  const dirs = ancestors(file && !virtual ? dirname(file) : cwd)
  const results: Project[] = []
  for (const server of servers) {
    if (id && id !== server.id) continue
    if (file && !virtual && !language(server, file)) continue
    if (file && virtual && !provider(server).schemes?.includes(file.split(':')[0])) continue
    const root = provider(server).root(dirs, server)
    if (!root) continue
    const key = fingerprint(pathKey(root) + '\0' + server.id)
    results.push({ root, server, key, cache: join(cache, key), idleSeconds: config.idleSeconds ?? defaultIdleSeconds })
  }
  return results
}

export function resolveFile(cwd: string, file: string, id?: string) {
  if (isVirtual(file)) return file
  const direct = resolve(cwd, file)
  if (existsSync(direct)) return realpathSync(direct)
  for (const { root } of projects(cwd, id)) {
    const path = resolve(root, file)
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

