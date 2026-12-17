import { existsSync } from 'node:fs'
import { mkdtemp, rm } from 'node:fs/promises'
import { join } from 'node:path'
import { catalog, Origin, platform, type PackageSpec } from './catalog.js'
import { messages } from './messages.js'
import { download, extract, getText, readJson, store, withLock, writeJson } from './storage.js'

interface MasonPackage {
  name: string
  source: {
    id: string
    extra_packages?: string[]
    asset?: { target: string | string[], file: string, bin: string }[]
  }
  bin: Record<string, string>
}

const upstream = 'https://github.com/mason-org/mason-registry/releases/latest/download/'
const archive = 'registry.json.zip'
const registry = 'registry.json'
const directory = join(store, 'mason')
const cache = join(directory, registry)
const versionPattern = /^(?:v?\d+\.\d+\.\d+(?:-[\w.-]+)?|\d{4}-\d{2}-\d{2})$/

export function packageVersion(spec: PackageSpec, requested?: string) {
  const version = requested ?? (spec.pinned || !existsSync(cache)
    ? spec.version : readJson<Record<string, string>>(cache)[spec.id] ?? spec.version)
  if (!versionPattern.test(version)) throw new Error(messages.invalidVersion + ' ' + version)
  return spec.origin === Origin.go && !version.startsWith('v') ? 'v' + version : version
}

function convert(spec: PackageSpec, item?: MasonPackage): [string, string] {
  const prefix = 'pkg:' + spec.origin + '/' + spec.name + '@'
  const source = item && decodeURIComponent(item.source.id)
  const asset = item?.source.asset?.find(entry => [entry.target].flat().includes(platform))
  const expected = spec.origin === Origin.github ? spec.asset : undefined
  const bin = expected ? '{{source.asset.bin}}' : spec.origin + ':' + spec.bin
  if (!source?.startsWith(prefix) || item?.bin[spec.bin] !== bin ||
      expected?.file !== asset?.file || expected?.bin !== asset?.bin ||
      JSON.stringify(spec.extras) !== JSON.stringify(item.source.extra_packages)) {
    throw new Error(messages.incompatibleRegistry + ' ' + spec.id)
  }
  return [spec.id, spec.pinned ? spec.version : packageVersion(spec, source.slice(prefix.length))]
}

export async function updateRegistry() {
  return withLock(directory, async () => {
    const dir = await mkdtemp(join(directory, 'update-'))
    try {
      const checksums = await getText(upstream + 'checksums.txt')
      const hash = checksums.trim().split(/\r?\n/).find(line => line.endsWith('  ' + archive))?.split(' ')[0]
      if (!hash) throw new Error(messages.missingDigest + ' ' + archive)
      const file = join(dir, archive)
      await download(upstream + archive, file, hash)
      await extract(file, dir)
      const entries = readJson<MasonPackage[]>(join(dir, registry))
      const versions = catalog.map(spec => convert(spec, entries.find(item => item.name === spec.id)))
      await writeJson(cache, Object.fromEntries(versions))
      return versions.map(([id, version]) => id + '@' + version)
    } finally {
      await rm(dir, { recursive: true, force: true })
    }
  })
}
