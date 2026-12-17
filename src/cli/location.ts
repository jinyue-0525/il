import { readFileSync, writeFileSync } from 'node:fs'
import { basename, join } from 'node:path'
import { cache, fingerprint } from '../core/workspace.js'
import type { Place } from '../modules/code/contracts.js'

const aliasPrefix = 'il://'
const aliasFile = (id: string) => join(cache, 'uri-' + id)

export function formatLocation({ path, line, column }: Place) {
  if (path.includes('://')) {
    const id = fingerprint(path)
    writeFileSync(aliasFile(id), path, { mode: 0o600 })
    path = aliasPrefix + id + '/' + basename(new URL(path).pathname)
  }
  return [path, line, column].join(':')
}

export function parseLocation(input: string): Place | undefined {
  const match = input.match(/^(.+):(\d+):(\d+)$/)
  if (!match) return
  const [, name, line, column] = match
  const path = name.startsWith(aliasPrefix) ? readFileSync(aliasFile(new URL(name).hostname), 'utf8') : name
  return { path, line: Number(line), column: Number(column) }
}
