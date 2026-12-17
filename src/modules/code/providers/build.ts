import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { XMLParser } from 'fast-xml-parser'

import { GradleSettings, MavenPom, JavaHome } from './jvm-config.js'
const xml = new XMLParser({ parseTagValue: false, trimValues: true })
const pom = (dir: string) => xml.parse(readFileSync(join(dir, MavenPom), 'utf8')).project
export const hasGradle = (dir: string) => GradleSettings.some(file => existsSync(join(dir, file)))

export function jdk(root: string) {
  if (process.env.IL_JAVA_HOME) return process.env.IL_JAVA_HOME
  const properties = existsSync(join(root, MavenPom)) ? pom(root).properties : undefined
  const version = properties?.['java.version'] ?? properties?.['maven.compiler.release'] ?? properties?.['maven.compiler.target']
  if (version && !version.includes('$')) {
    return execFileSync(JavaHome, ['-v', version], { encoding: 'utf8' }).trim()
  }
  return process.env.JAVA_HOME ?? execFileSync(JavaHome, { encoding: 'utf8' }).trim()
}

export function projectRoot(dirs: string[]) {
  const first = dirs.findIndex(dir => hasGradle(dir) || existsSync(join(dir, MavenPom)))
  if (first < 0) return
  let root = dirs[first]
  if (hasGradle(root)) return root
  for (const dir of dirs.slice(first + 1)) {
    if (!existsSync(join(dir, MavenPom))) continue
    const modules: string[] = [pom(dir).modules?.module ?? []].flat()
    if (modules.some(mod => resolve(dir, mod) === root)) root = dir
  }
  return root
}
