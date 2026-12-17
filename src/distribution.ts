import { existsSync, lstatSync, readFileSync, readlinkSync, realpathSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { InstallPath } from './modules/code/providers/jvm-config.js'
import { binDirectory, pathKey, windows } from './core/platform.js'

export const root = dirname(import.meta.dirname)
export function packageInfo(directory: string): { name: string, version: string, engines: { node: string } } {
  return JSON.parse(readFileSync(join(directory, 'package.json'), 'utf8'))
}
export const pkg = packageInfo(root)
export const Method = { source: 'source', npm: 'npm', brew: 'brew', release: 'release' } as const
export type Method = typeof Method[keyof typeof Method]
export const formula = 'jinyue-0525/tap/il'
export const localBin = windows ? binDirectory : join(binDirectory, 'il')
export const releaseRoot = join(InstallPath, 'cli')
export const skills = [process.env.CODEX_HOME ?? join(homedir(), '.codex'), join(homedir(), '.claude')]
  .map(home => join(home, 'skills/il'))
export const skillSource = join(root, 'skills/il')
export const skillFile = 'SKILL.md'
export const entrypoint = join(root, windows ? 'bin' : 'bin/il')
export const releaseLauncher = windows ? entrypoint : join(root, 'bin/il-local')
export const versionFile = join(InstallPath, 'installed-version')
export const versionId = root + '@' + pkg.version

export function method(): Method {
  if (existsSync(join(root, '.il-release')) && root === realpathSync(releaseRoot) && !existsSync(join(root, '.git'))) return Method.release
  if (existsSync(join(root, 'src/cli.ts'))) return Method.source
  if (process.env.IL_INSTALL_METHOD === Method.brew) return Method.brew
  return Method.npm
}

export function linkedTo(target: string, source: string) {
  return lstatSync(target, { throwIfNoEntry: false })?.isSymbolicLink() === true &&
    pathKey(resolve(dirname(target), readlinkSync(target))) === pathKey(source)
}
