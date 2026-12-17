import { existsSync } from 'node:fs'
import { readdir, rm } from 'node:fs/promises'
import { join } from 'node:path'
import { getSpec, type PackageSpec, vscode } from './catalog.js'
import { install, installed, type InstalledPackage } from './install.js'
import { messages } from './messages.js'
import { packageVersion, updateRegistry } from './registry.js'
import { readJson, stage, store, withLock, writeJson } from './storage.js'

export { type InstalledPackage, updateRegistry, withLock }
export { store } from './storage.js'

const folder = (spec: PackageSpec) => join(store, spec.name === vscode ? vscode : spec.id)
const receipt = (spec: PackageSpec) => join(folder(spec), spec.id + '.json')

export function getPackage(id: string, version?: string): InstalledPackage | undefined {
  const spec = getSpec(id)
  const file = receipt(spec)
  if (!existsSync(file)) return
  const selected = packageVersion(spec, version ?? readJson<string>(file))
  const dir = join(folder(spec), selected)
  return existsSync(dir) ? installed(spec, selected, dir) : undefined
}

export async function ensurePackage(id: string, version?: string, autoInstall = true): Promise<InstalledPackage> {
  const existing = getPackage(id, version)
  if (existing) return existing
  if (!autoInstall) throw new Error(messages.autoInstallOff + ' ' + id)
  const spec = getSpec(id)
  const selected = packageVersion(spec, version)
  const dir = join(folder(spec), selected)
  return withLock(folder(spec), async () => {
    await stage(dir, path => install(spec, selected, path))
    await writeJson(receipt(spec), selected)
    return installed(spec, selected, dir)
  })
}

export async function updatePackage(id: string, version?: string) {
  const spec = getSpec(id)
  if (!version) await updateRegistry()
  return ensurePackage(id, packageVersion(spec, version))
}

export async function removePackage(id: string) {
  const spec = getSpec(id)
  const dir = folder(spec)
  await withLock(dir, async () => {
    await rm(receipt(spec), { force: true })
    const files = await readdir(dir)
    if (!files.some(name => name.endsWith('.json'))) await rm(dir, { recursive: true, force: true })
  })
}
