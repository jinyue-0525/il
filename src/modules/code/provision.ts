import { rm } from 'node:fs/promises'
import { messages } from '../../messages.js'
import { ensurePackage, getPackage, removePackage, updatePackage, withLock } from './packages/index.js'
import { installed, jvmPackage, provision } from './providers/jvm-install.js'
import { provider, servers } from './projects.js'
import type { Project, ServerConfig } from './provider.js'

export function installation(server: ServerConfig) {
  const { id, version } = server
  if (server.package) return getPackage(server.package, version)
  const jvm = jvmPackage(id)
  if (jvm?.command !== server.command[0]) return { version: messages.local, path: server.command[0] }
  if (version && version !== jvm.version) throw new Error(messages.pinned + ' ' + jvm.version)
  return installed(jvm) ? jvm : undefined
}

export async function installServer(server: ServerConfig, update = false) {
  const { id, version } = server
  if (server.package) return (update ? updatePackage : ensurePackage)(server.package, version)
  const jvm = jvmPackage(id)
  if (!jvm || jvm.command !== server.command[0]) throw new Error(messages.notManaged + ' ' + id)
  if (!installation(server)) await provision(jvm)
  return jvm
}

export async function removeServer(server: ServerConfig) {
  if (server.package) return removePackage(server.package)
  const jvm = jvmPackage(server.id)
  if (!jvm || jvm.command !== server.command[0]) throw new Error(messages.notManaged + ' ' + server.id)
  await withLock(jvm.path + '-install', () => rm(jvm.path, { recursive: true, force: true }))
}

export async function prepare(input: Project, progress: (message: string) => void) {
  const project = { ...input }
  const { server } = project
  const pkg = installation(server)
  if (!pkg) {
    if (!server.autoInstall) throw new Error(messages.manual + ' ' + server.id)
    progress(messages.installing + ' ' + server.id)
  }
  if (server.package) {
    const installed = await ensurePackage(server.package, server.version, server.autoInstall)
    project.managedPath = installed.path
    project.server = { ...server, command: [...installed.command, ...server.command.slice(1)],
      env: { ...installed.env, ...server.env } }
  } else if (!pkg) await installServer(server)
  const { env } = project.server
  if (env) project.server = { ...project.server, env: Object.fromEntries(
    Object.entries(env).map(([key, value]) => [key, value?.replaceAll('${cache}', project.cache)])) }
  await provider(server).prepare?.(project, servers)
  return project
}
