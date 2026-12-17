import { Transport } from './protocol.js'
import { extname, isAbsolute, join, relative } from 'node:path'
import { inProject, pathKey, portablePath, windows } from '../../core/platform.js'
import { fileURLToPath, pathToFileURL } from 'node:url'
import type { Position, Range } from 'vscode-languageserver-protocol/node'
import type { Place, SymbolResult, SymbolType } from './contracts.js'

export interface Point { uri: string, position: Position }

export interface Target extends Point {
  servers: string[]
  signature: string
  kind: SymbolType
  range?: Range
}

export function toPoint(place: Place): Point {
  return {
    uri: isAbsolute(place.path) ? pathToFileURL(place.path).href : place.path,
    position: { line: place.line - 1, character: place.column - 1 }
  }
}

export const documentKey = (uri: string) =>
  windows && uri.startsWith(Transport.file) ? pathKey(fileURLToPath(uri)) : uri

export function translateUri(uri: string, from: string, to: string) {
  if (from === to || !uri.startsWith(Transport.file)) return uri
  const file = fileURLToPath(uri)
  return inProject(from, file) ? pathToFileURL(join(to, relative(from, file))).href : uri
}

export function translateLocations(value: unknown, from: string, to: string) {
  if (from === to || !value || typeof value !== 'object') return
  for (const [key, entry] of Object.entries(value)) {
    if ((key === 'uri' || key === 'targetUri') && typeof entry === 'string') {
      Reflect.set(value, key, translateUri(entry, from, to))
    } else if (key !== 'data') translateLocations(entry, from, to)
  }
}

export function key(p: Point) {
  return documentKey(p.uri) + ':' + p.position.line + ':' + p.position.character
}
export function location(root: string, p: Point): Place {
  const file = p.uri.startsWith(Transport.file) ? fileURLToPath(p.uri) : p.uri
  return {
    path: isAbsolute(file) && inProject(root, file) ? portablePath(relative(root, file)) : file,
    line: p.position.line + 1, column: p.position.character + 1
  }
}
export function describe(root: string, target: Target): SymbolResult {
  const language = target.uri.startsWith(Transport.file) ? extname(fileURLToPath(target.uri)).slice(1) : undefined
  return { language, kind: target.kind, signature: target.signature, location: location(root, target), servers: target.servers }
}
export const contains = (range: Range, p: Position) =>
  (p.line > range.start.line || p.line === range.start.line && p.character >= range.start.character) &&
  (p.line < range.end.line || p.line === range.end.line && p.character < range.end.character)

export function merge<T extends { servers: string[] }>(items: T[], keyOf: (item: T) => string) {
  const found = new Map<string, T>()
  for (const item of items) {
    const id = keyOf(item)
    const old = found.get(id)
    if (old) old.servers = [...new Set([...old.servers, ...item.servers])]
    else found.set(id, item)
  }
  return [...found.values()]
}
