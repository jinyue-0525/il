import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { executable, pathKey, windows } from '../../../core/platform.js'
import { XMLParser } from 'fast-xml-parser'

import { Binaries, GradleSettings, MavenPom, JavaHome, jdtMinimum } from './jvm-config.js'
const xml = new XMLParser({ parseTagValue: false, trimValues: true })
const pom = (dir: string) => xml.parse(readFileSync(join(dir, MavenPom), 'utf8')).project
export const hasGradle = (dir: string) => GradleSettings.some(file => existsSync(join(dir, file)))

export const javaVersion = (home: string) =>
  readFileSync(join(home, 'release'), 'utf8').split('JAVA_VERSION="')[1].split('"')[0]

function systemJdk(version?: string) {
  if (windows) {
    const configured = version && process.env['JAVA_HOME_' + Number.parseInt(version) + '_X64']
    if (configured) return configured
    const javac = spawnSync('where.exe', [executable('javac')], { encoding: 'utf8', windowsHide: true })
    const homes = javac.stdout.trim().split(/\r?\n/).filter(Boolean).map(file => dirname(dirname(file)))
    return homes.find(home => existsSync(join(home, 'release')) &&
      (!version || Number.parseInt(javaVersion(home)) === Number.parseInt(version)))
  }
  const result = spawnSync(JavaHome, version ? ['-v', version] : [], { encoding: 'utf8' })
  if (result.status === 0) return result.stdout.trim()
  return undefined
}

export function runtimeJdk() {
  if (process.env.IL_JDT_JAVA_HOME) return process.env.IL_JDT_JAVA_HOME
  if (existsSync(Binaries.javaHome)) return Binaries.javaHome
  const candidates = [process.env.JAVA_HOME, systemJdk(jdtMinimum + '+')]
  return candidates.find(home => home && existsSync(join(home, 'release')) &&
    Number.parseInt(javaVersion(home)) >= jdtMinimum) ?? Binaries.javaHome
}

export function jdk(root: string) {
  if (process.env.IL_JAVA_HOME) return process.env.IL_JAVA_HOME
  const properties = existsSync(join(root, MavenPom)) ? pom(root).properties : undefined
  const version = properties?.['java.version'] ?? properties?.['maven.compiler.release'] ?? properties?.['maven.compiler.target']
  const requested = version && !version.includes('$') ? systemJdk(version) : undefined
  return requested ?? process.env.JAVA_HOME ?? systemJdk() ?? runtimeJdk()
}

export function projectRoot(dirs: string[]) {
  const first = dirs.findIndex(dir => hasGradle(dir) || existsSync(join(dir, MavenPom)))
  if (first < 0) return
  let root = dirs[first]
  if (hasGradle(root)) return root
  for (const dir of dirs.slice(first + 1)) {
    if (!existsSync(join(dir, MavenPom))) continue
    const modules: string[] = [pom(dir).modules?.module ?? []].flat()
    if (modules.some(mod => pathKey(resolve(dir, mod)) === pathKey(root))) root = dir
  }
  return root
}
