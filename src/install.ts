import { existsSync, lstatSync, mkdirSync, readFileSync, readlinkSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs'
import { dirname, resolve, sep } from 'node:path'
import { dataDirectory, pathKey, windows } from './core/platform.js'
import { updateUserPath } from './windows.js'
import { Method, method, entrypoint, localBin, releaseLauncher, skills, skillSource, versionFile, versionId } from './distribution.js'
import { messages } from './messages.js'

function link(source: string, target: string) {
  mkdirSync(dirname(target), { recursive: true })
  const existing = lstatSync(target, { throwIfNoEntry: false })
  if (existing) {
    const old = existing.isSymbolicLink() && resolve(dirname(target), readlinkSync(target))
    if (old && pathKey(old) === pathKey(source)) return
    const previous = existsSync(versionFile) && readFileSync(versionFile, 'utf8')
    if (!old || !previous || !pathKey(old).startsWith(pathKey(previous.slice(0, previous.lastIndexOf('@')) + sep))) {
      throw new Error(messages.occupied + ' ' + target)
    }
    unlinkSync(target)
  }
  symlinkSync(source, target, windows ? 'junction' : undefined)
}

export function install() {
  mkdirSync(dataDirectory, { recursive: true })
  const channel = method()
  switch (channel) {
    case Method.source: link(entrypoint, localBin); break
    case Method.release: link(releaseLauncher, localBin); break
    case Method.brew:
    case Method.npm: break
  }
  for (const target of skills) link(skillSource, target)
  if (windows && (channel === Method.source || channel === Method.release)) updateUserPath(true)
  writeFileSync(versionFile, versionId)
}
