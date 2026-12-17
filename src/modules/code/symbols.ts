import { inProject } from '../../core/platform.js'
import type { SymbolType } from './contracts.js'
import { basename } from 'node:path'
import { messages } from '../../messages.js'
import { Features, Transport } from './protocol.js'
import * as LSP from 'vscode-languageserver-protocol/node'
import { fileURLToPath, pathToFileURL } from 'node:url'
import type { DocumentSymbol, Location, LocationLink, Position, Range, SymbolInformation, WorkspaceSymbol } from 'vscode-languageserver-protocol/node'
import type { Declaration, Source } from './provider.js'
import { language } from './projects.js'
import type { Session } from './session.js'
import { contains, key, merge, type Point, type Target } from './points.js'
import type { CodeRequest } from './context.js'

export function point(item: Location | LocationLink): Point {
  return 'targetUri' in item ? { uri: item.targetUri, position: item.targetSelectionRange.start }
    : { uri: item.uri, position: item.range.start }
}

const names: SymbolType[] = ['unknown','file','module','namespace','package','class','method','property','field','constructor',
  'enum','interface','function','variable','constant','string','number','boolean','array','object','key','null','enumMember','struct','event','operator','typeParameter']

const documentIndexes = new WeakMap<Session, Map<string, { time: number, entries: Declaration[] }>>()

export class Symbols {
  workspace: CodeRequest
  private ids = new Map<string, string>()
  private sources = new Map<string, Promise<Source | undefined>>()
  private parsed = new Map<string, Promise<Declaration[]>>()
  constructor(workspace: CodeRequest) { this.workspace = workspace }

  async read(s: Session, uri: string) {
    const id = s.cacheKey(uri)
    this.ids.set(s.id + uri, id)
    const old = this.sources.get(id)
    if (old) return old
    const task = s.read(uri)
    const source = uri.startsWith(Transport.file) ? task : task.catch(e => {
      this.workspace.problem(s.id, e)
      return undefined
    })
    this.sources.set(id, source)
    return source
  }

  async outline(s: Session, uri: string) {
    const id = s.cacheKey(uri)
    const old = this.parsed.get(id)
    if (old) return old
    const result = this.parse(s, uri)
    this.parsed.set(id, result)
    return result
  }

  async confirm(s: Session, target: Target, at: Point) {
    if (target.kind === 'position' || !s.adapter.reads || !target.uri.startsWith(Transport.file) ||
      language(s.project.server, fileURLToPath(target.uri))) return true
    const defs = await this.resolve(s, at)
    if (defs.length === 1 && key(defs[0]) === key(target)) return true
    this.workspace.notes.add(messages.overload)
    return false
  }

  private async parse(s: Session, uri: string) {
    if (s.adapter.declarations) {
      const source = await this.read(s, uri)
      if (!source) return []
      return s.adapter.declarations(source)
    }
    if (!s.supports(Features.outline)) return []
    await s.open(uri)
    const tree = await s.request<(DocumentSymbol | SymbolInformation)[] | null>(LSP.DocumentSymbolRequest.method, { textDocument: { uri } })
    const entries: Declaration[] = []
    function add(item: DocumentSymbol | SymbolInformation, owner = '') {
      const label = (owner ? owner + '#' : '') + item.name
      const flat = 'location' in item
      const range = flat ? item.location.range : item.range
      entries.push({ name: item.name, signature: label + (!flat && item.detail ? ' ' + item.detail : ''),
        position: flat ? range.start : item.selectionRange.start, range, kind: names[item.kind] })
      if (!flat) item.children?.forEach(n => add(n, label))
    }
    tree?.forEach(item => add(item))
    if (!entries.length && s.adapter.extraDeclarations) {
      const doc = await this.read(s, uri)
      if (doc) return s.adapter.extraDeclarations(doc)
    }
    return entries
  }

  async at(s: Session, p: Point, exact = false): Promise<Target | undefined> {
    const entries = await this.outline(s, p.uri)
    const entry = entries.find(d => d.position.line === p.position.line && d.position.character <= p.position.character &&
      p.position.character < d.position.character + d.name.length)
      ?? (!exact && entries.findLast(d => contains(d.range, p.position)))
    return entry ? { ...entry, uri: p.uri, servers: [s.id] } : undefined
  }

  async resolve(s: Session, p: Point, method: string = LSP.DefinitionRequest.method, readSource = false): Promise<Target[]> {
    if (readSource) {
      if (p.uri.startsWith(Transport.file) && !p.position.line && !p.position.character &&
        s.adapter.wholeFile?.includes(language(s.project.server, fileURLToPath(p.uri)))) {
        const doc = await this.read(s, p.uri)
        if (doc) return [{ ...p, kind: 'file', signature: basename(p.uri), servers: [s.id],
          range: { start: p.position, end: { line: doc.text.split('\n').length, character: 0 } } }]
      }
      const direct = await this.at(s, p, true)
      if (direct) return [direct]
    }
    s.require(method === Features.def.method ? Features.def : Features.impl)
    await s.open(p.uri)
    const found = await s.request<Location | (Location | LocationLink)[] | null>(method,
      { textDocument: { uri: p.uri }, position: p.position })
    const items = Array.isArray(found) ? found : found ? [found] : []
    return Promise.all(items.map(async item => {
      const pos = point(item)
      if (!s.adapter.declarations && !readSource && !pos.uri.startsWith(Transport.file)) {
        return { ...pos, signature: basename(pos.uri), kind: 'symbol', servers: [s.id] }
      }
      const target = await this.at(s, pos, true)
      if (target) return s.adapter.declarations ? target : { ...target, position: pos.position }
      const range = 'targetUri' in item ? item.targetSelectionRange : item.range
      const source = await this.read(s, pos.uri)
      const name = decodeURIComponent(basename(pos.uri.split('?')[0]))
      const label = source && extract(source.text, range)
      if (!label && source) {
        const entries = await this.outline(s, pos.uri)
        const type = entries.find(d => d.name === name.split('.')[0])
        if (type) return { ...type, uri: pos.uri, servers: [s.id] }
      }
      const full = 'targetRange' in item && contains(item.targetRange, item.targetSelectionRange.start) &&
        (item.targetRange.start.character !== range.start.character || item.targetRange.end.character !== range.end.character ||
          item.targetRange.end.line !== range.end.line) ? item.targetRange : undefined
      const whole = source && s.adapter.wholeFile?.includes(source.language) && !range.end.line && !range.end.character
      return { ...pos, signature: label?.split('\n')[0] || name, kind: whole ? 'file' : 'symbol', servers: [s.id],
        range: whole ? { start: range.start, end: { line: source.text.split('\n').length, character: 0 } } : full }
    }))
  }

  private async search(s: Session, input: string, fuzzy: boolean): Promise<Target[]> {
    const plan = s.adapter.symbolQuery?.(input, fuzzy, s)
    const matches: Target[] = []
    const accepts = (name: string) => fuzzy ? name.toLowerCase().includes(input.toLowerCase()) : name === input
    const searchable = s.supports(Features.symbols)
    const result = searchable ? await s.request<WorkspaceSymbol[] | null>(LSP.WorkspaceSymbolRequest.method,
      { query: plan?.query ?? input }) : undefined
    if (!searchable || !result?.length && s.project.server.documentFallback) {
      s.require(Features.outline)
      const index = documentIndexes.get(s) ?? new Map()
      documentIndexes.set(s, index)
      for (const [file, time] of s.project.files ?? []) {
        const uri = pathToFileURL(file).href
        const cached = index.get(uri)
        const entries: Declaration[] = cached?.time === time ? cached.entries : await this.outline(s, uri)
        index.set(uri, { entries, time })
        for (const d of entries) if (accepts(d.name)) matches.push({ ...d, uri, servers: [s.id] })
      }
      return matches
    }
    for (const sym of result ?? []) {
      const { uri } = sym.location
      const local = uri.startsWith(Transport.file) && inProject(s.root, fileURLToPath(uri))
      if (local && !language(s.project.server, fileURLToPath(uri))) continue
      if (plan && !plan.accept(sym, local)) continue
      const at = 'range' in sym.location ? sym.location.range.start : undefined
      if (!plan) {
        if (!accepts(sym.name)) continue
        const outline = local ? await this.outline(s, uri) : []
        const declaration = outline.find(d => d.name === sym.name && (!at || at.line === d.position.line || contains(d.range, at)))
        if (declaration) matches.push({ ...declaration, uri, servers: [s.id] })
        else if (at) matches.push({ uri, position: at, signature: [sym.containerName, sym.name].filter(Boolean).join('.'),
          kind: names[sym.kind], servers: [s.id] })
        continue
      }
      const entries = await this.outline(s, uri)
      for (const d of entries) {
        if (!plan.match(d, sym)) continue
        if (at && local && d.name === sym.name && !contains(d.range, at) && at.line !== d.position.line) continue
        matches.push({ ...d, uri, servers: [s.id] })
      }
    }
    if (plan?.fields && (fuzzy || !matches.length)) {
      for (const d of await plan.fields(s.project.files ?? new Map())) matches.push({ ...d, servers: [s.id] })
    }
    return matches
  }

  async named(input: string, fuzzy: boolean) {
    const all = await this.workspace.map(this.workspace.engines, s => this.search(s, input, fuzzy))
    const local = all.filter(d => d.uri.startsWith(Transport.file) && inProject(this.workspace.root, fileURLToPath(d.uri)))
    let items = merge(local.length ? local : all, key)
    if (!local.length && items.length > 1) {
      const seen = new Map<string, Target>()
      const kept = []
      for (const item of items) {
        const cacheKey = this.ids.get(item.servers[0] + item.uri)
        const source = cacheKey && await this.sources.get(cacheKey)
        const id = source && item.range ? item.signature + ':' + item.position.line + '\n' + extract(source.text, item.range) : key(item)
        const other = seen.get(id)
        if (other) other.servers.push(...item.servers)
        else { kept.push(item); seen.set(id, item) }
      }
      items = kept
    }
    return items.sort((a, b) => a.signature.localeCompare(b.signature) || key(a).localeCompare(key(b)))
  }

}

export function extract(text: string, range: Range) {
  const lines = text.split('\n')
  const offset = (p: Position) => lines.slice(0, p.line).reduce((n, line) => n + line.length + 1, 0) + p.character
  return text.slice(offset(range.start), offset(range.end))
}
