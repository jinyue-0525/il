import { createHash } from 'node:crypto'
import { existsSync, readFileSync, realpathSync } from 'node:fs'
import { basename, dirname, join, resolve } from 'node:path'
import { cacheDirectory, home, pathKey, windows } from './platform.js'

const configFile = process.env.IL_CONFIG ?? join(home, '.config/il/config.json')
if (process.env.IL_CONFIG) process.env.IL_CONFIG = resolve(configFile)
export const config: Record<string, unknown> = process.env.IL_CONFIG || existsSync(configFile) ? JSON.parse(readFileSync(configFile, 'utf8')) : {}
export const GitDirectory = '.git'
export const SocketExtension = '.sock'
const cacheKeyLength = 16
export const cache = cacheDirectory
export const fingerprint = (key: string) => createHash('sha256').update(JSON.stringify([key, config])).digest('hex').slice(0, cacheKeyLength)
export const socketPath = (root: string) =>
  join(cache, fingerprint(windows ? pathKey(home + '\0' + root) : root) + SocketExtension)
export const endpoint = (socket: string) => windows ? '\\\\.\\pipe\\il-' + basename(socket, SocketExtension) : socket

export function ancestors(dir: string) {
  const dirs = []
  for (let current = realpathSync(dir); ; current = dirname(current)) {
    dirs.push(current)
    if (existsSync(join(current, GitDirectory)) || dirname(current) === current) return dirs
  }
}

export interface Resource {
  readonly active: boolean
  reap(): Promise<void>
  dispose(): Promise<void>
}

export class Workspace {
  readonly root: string
  private resources = new Map<string, Resource>()
  private requests = new Set<AbortController>()
  constructor(root: string) { this.root = realpathSync(root) }

  get<T extends Resource>(id: string) { return this.resources.get(id) as T | undefined }
  resource<T extends Resource>(id: string, create: () => T): T {
    const old = this.get<T>(id)
    if (old) return old
    const value = create()
    this.resources.set(id, value)
    return value
  }

  begin() {
    const controller = new AbortController()
    this.requests.add(controller)
    return { signal: controller.signal, cancel: () => controller.abort(), finish: () => this.requests.delete(controller) }
  }
  get active() { return this.requests.size > 0 || [...this.resources.values()].some(r => r.active) }
  async reap() { await Promise.all([...this.resources.values()].map(r => r.reap())) }
  async close() { await Promise.all([...this.resources.values()].map(r => r.dispose())) }
}
