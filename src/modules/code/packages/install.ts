import { createReadStream, createWriteStream, existsSync } from 'node:fs'
import { chmod, mkdir, rm } from 'node:fs/promises'
import { delimiter, dirname, join } from 'node:path'
import { pipeline } from 'node:stream/promises'
import { createGunzip } from 'node:zlib'
import { executable, windows } from '../../../core/platform.js'
import { Origin, type PackageSpec, versionToken, vuePlugin } from './catalog.js'
import { messages } from './messages.js'
import { ensureRuntime, Runtime } from './runtimes.js'
import { download, extract, getText, readJson, run, store, writeJson } from './storage.js'

interface GitHubRelease {
  assets: { name: string, digest?: string }[]
}

interface NpmManifest {
  bin: Record<string, string> | string
}

export interface InstalledPackage {
  id: string
  version: string
  path: string
  command: string[]
  env?: NodeJS.ProcessEnv
}

const runtimeFile = 'runtime.json'
const npmOptions = ['install', '--global=false', '--ignore-scripts', '--no-audit', '--no-fund', '--no-bin-links', '--save-exact']
const toolInstall = ['tool', 'install', '--source', 'https://api.nuget.org/v3/index.json']
const goInstall = { GOWORK: 'off', GOSUMDB: 'sum.golang.org' }
const dotnet = { DOTNET_NOLOGO: '1', DOTNET_CLI_TELEMETRY_OPTOUT: '1' }
const executableMode = 0o755
const digestPrefix = 'sha256:'
const execPrefix = 'exec:'

function environment(spec: PackageSpec, runtime: string) {
  const bin = dirname(runtime)
  return {
    PATH: bin + delimiter + process.env.PATH,
    ...spec.runtime === Runtime.dotnet && { ...dotnet, DOTNET_ROOT: bin }
  }
}

function command(spec: PackageSpec, version: string, path: string) {
  switch (spec.origin) {
    case Origin.npm: {
      const root = join(path, 'node_modules', spec.name)
      const { bin } = readJson<NpmManifest>(join(root, 'package.json'))
      return [process.execPath, join(root, typeof bin === 'string' ? bin : bin[spec.bin])]
    }
    case Origin.go:
    case Origin.nuget: return [join(path, executable(spec.bin))]
    case Origin.github: {
      const bin = spec.asset.bin.replace(versionToken, version)
      return [join(path, bin.startsWith(execPrefix) ? bin.slice(execPrefix.length) : bin)]
    }
  }
}

export function installed(spec: PackageSpec, version: string, path: string): InstalledPackage {
  const env = spec.runtime && environment(spec, readJson<string>(join(path, runtimeFile)))
  return { id: spec.id, version, path, command: command(spec, version, path), env }
}

export async function install(spec: PackageSpec, version: string, dir: string) {
  const runtime = spec.runtime && await ensureRuntime(spec.runtime)
  if (runtime) await writeJson(join(dir, runtimeFile), runtime)
  const options = { cwd: dir, windowsHide: true }
  const env = { ...process.env, ...runtime && environment(spec, runtime) }
  switch (spec.origin) {
    case Origin.npm: {
      const npm = await ensureRuntime(Runtime.npm)
      const extra = spec.extras?.map(item => item === vuePlugin ? item + '@' + version : item) ?? []
      await run(process.execPath, [npm, ...npmOptions, '--prefix', dir, spec.name + '@' + version, ...extra], options)
      break
    }
    case Origin.go:
      await run(executable(Runtime.go), ['install', spec.name + '@' + version], {
        ...options, env: { ...env, ...goInstall, GOBIN: dir, GOPATH: join(store, 'go') }
      })
      break
    case Origin.nuget:
      await run(executable(Runtime.dotnet), [...toolInstall, '--tool-path', dir, '--version', version, spec.name], { ...options, env })
      break
    case Origin.github: {
      const [name, destination = ''] = spec.asset.file.replace(versionToken, version).split(':')
      const archive = join(dir, name)
      let hash = spec.asset.sha256
      if (spec.version !== version) {
        const release: GitHubRelease = JSON.parse(await getText('https://api.github.com/repos/' + spec.name + '/releases/tags/' + version))
        const digest = release.assets.find(asset => asset.name === name)?.digest
        if (!digest?.startsWith(digestPrefix)) throw new Error(messages.missingDigest + ' ' + name)
        hash = digest.slice(digestPrefix.length)
      }
      const url = 'https://github.com/' + spec.name + '/releases/download/' + version + '/' + name
      await download(url, archive, hash)
      if (name.endsWith('.gz') && !name.endsWith('.tar.gz')) {
        await pipeline(createReadStream(archive), createGunzip(), createWriteStream(command(spec, version, dir)[0]))
        await rm(archive)
      } else {
        const target = join(dir, destination)
        if (destination) await mkdir(target)
        await extract(archive, target)
      }
      break
    }
  }
  const binary = command(spec, version, dir).at(-1)
  if (!binary || !existsSync(binary)) throw new Error(messages.missingBinary + ' ' + spec.bin)
  if (spec.origin === Origin.github && !windows) await chmod(binary, executableMode)
}
