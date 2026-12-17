import { inProject } from '../../core/platform.js'
import { messages } from '../../messages.js'
import { Cmd, State, Direction } from './contracts.js'
import { Features, Severity, Transport } from './protocol.js'
import * as LSP from 'vscode-languageserver-protocol/node'
import { fileURLToPath, pathToFileURL } from 'node:url'
import type { CallHierarchyItem, CallHierarchyIncomingCall, CallHierarchyOutgoingCall, Location, Position } from 'vscode-languageserver-protocol/node'
import type { Command, Edge, FileReport, Input, Outcome, Output, Reference } from './contracts.js'
import { contains, describe, key, location, merge, toPoint, type Point, type Target } from './points.js'
import { CodeRequest } from './context.js'
import { extract, point, Symbols } from './symbols.js'
import { language, provider } from './projects.js'
import { CommandError, errorText } from '../../core/dispatch.js'

const params = (p: Point) => ({ textDocument: { uri: p.uri }, position: p.position })
type Lookup = { [K in Command]: Input<K> extends { target: unknown } ? K : never }[Command]
type Handler<K extends Command> = (ctx: CodeRequest, input: Input<K>) => Promise<Outcome<K>>

function lookup<K extends Lookup>(command: K, run: (symbols: Symbols, target: Target, input: Input<K>) => Promise<Output<K>>): Handler<K> {
  return async (ctx, input) => {
    const symbols = new Symbols(ctx)
    const { target } = input
    let matches: Target[]
    if ('position' in target) {
      const pos = toPoint(target.position)
      const engines = ctx.candidates(pos.uri)
      matches = merge(await ctx.map(engines, async s => {
        if (command === Cmd.source) return symbols.resolve(s, pos, Features.def.method, true)
        if (!s.adapter.declarations) return []
        const entry = await symbols.at(s, pos, true)
        if (entry) return [entry]
        return ctx.engines.length > 1 && s.supports(Features.def) ? symbols.resolve(s, pos) : []
      }), key)
      if (!matches.length && command !== Cmd.source) {
        matches = [{ ...pos, servers: engines.map(e => e.server.id), signature: '', kind: 'position' }]
      }
    } else matches = await symbols.named(target.symbol, false)
    if (command === Cmd.source && 'symbol' in target && matches.length === 1 && !matches[0].range) {
      const [item] = matches
      matches = merge(await ctx.map(ctx.candidates(item.uri), s => symbols.resolve(s, item, Features.def.method, true)), key)
      if (!matches.length) throw new CommandError(State.unsupported, messages.noRange)
    }
    if (!matches.length) return { status: State.empty }
    if (matches.length > 1) return { status: State.ambiguous, candidates: matches.map(m => describe(ctx.root, m)) }
    if (command !== Cmd.source) ctx.coverage()
    const data = await run(symbols, matches[0], input)
    const empty = ('references' in data && !data.references.length) ||
      ('implementations' in data && !data.implementations.length) || ('edges' in data && !data.edges.length)
    return { status: empty ? State.empty : State.ok, data }
  }
}

const refs = lookup(Cmd.refs, async (symbols, target) => {
  const ctx = symbols.workspace
  const hits = await ctx.map(ctx.candidates(target.uri, true), async s => {
    s.require(Features.refs)
    await s.open(target.uri)
    const whole = s.adapter.wholeFile?.includes(language(s.project.server, fileURLToPath(target.uri))) &&
      !target.position.line && !target.position.character
    const refs = whole && s.adapter.fileReferences ? await s.adapter.fileReferences(target.uri, s.connection) :
      await s.request<Location[] | null>(LSP.ReferencesRequest.method,
      { ...params(target), context: { includeDeclaration: false } })
    const rows = []
    for (const ref of refs ?? []) {
      const at = point(ref)
      if (at.uri === target.uri && (contains(ref.range, target.position) || key(at) === key(target))) continue
      if (!await symbols.confirm(s, target, at)) continue
      const doc = await symbols.read(s, at.uri)
      rows.push({ ...at, servers: [s.id], text: doc?.text.split('\n')[at.position.line]?.trim() })
    }
    return rows
  })
  const references: Reference[] = merge(hits, key).sort((a,b) => a.uri.localeCompare(b.uri) ||
    a.position.line - b.position.line || a.position.character - b.position.character)
    .map(row => ({ location: location(ctx.root, row), servers: row.servers, text: row.text }))
  return { declaration: describe(ctx.root, target), references, fileCount: new Set(references.map(r => r.location.path)).size }
})

const symbol: Handler<typeof Cmd.symbol> = async (ctx, input) => {
  const items = await new Symbols(ctx).named(input.keyword, true)
  return { status: items.length ? State.ok : State.empty, data: { symbols: items.map(t => describe(ctx.root, t)) } }
}

const def: Handler<typeof Cmd.def> = async (ctx, { position }) => {
  const symbols = new Symbols(ctx)
  const pos = toPoint(position)
  const targets = merge(await ctx.map(ctx.candidates(pos.uri), s => symbols.resolve(s, pos)), key)
  if (!targets.length) ctx.coverage()
  const definitions = targets.map(t => describe(ctx.root, t))
  return { status: !targets.length ? State.empty : targets.length > 1 ? State.ambiguous : State.ok, data: { definitions } }
}

const impl = lookup(Cmd.impl, async (symbols, target) => {
  const ctx = symbols.workspace
  const found = await ctx.map(ctx.candidates(target.uri, true),
    s => symbols.resolve(s, target, LSP.ImplementationRequest.method))
  const implementations = merge(found, key).filter(t => key(t) !== key(target)).map(t => describe(ctx.root, t))
  return { declaration: describe(ctx.root, target), implementations }
})

const source = lookup(Cmd.source, async (symbols, item) => {
  const ctx = symbols.workspace
  const [project] = ctx.engines.filter(p => item.servers.includes(p.server.id))
  const doc = await ctx.use(project, s => symbols.read(s, item.uri))
  const declaration = describe(ctx.root, item)
  if (!doc || !item.range) {
    throw new CommandError(State.unsupported, messages.noRange)
  }
  return { declaration, origin: doc.origin, text: extract(doc.text, item.range) }
})

async function calls(symbols: Symbols, root: Target, incoming: boolean, depth: number) {
  const ctx = symbols.workspace
  const direction = incoming ? LSP.CallHierarchyIncomingCallsRequest.method : LSP.CallHierarchyOutgoingCallsRequest.method
  const positions = new Map<string, Map<string, Position>>()
  async function visit(target: Target, path: string[]): Promise<Edge[]> {
    const edges = await ctx.map(ctx.candidates(target.uri, incoming), async s => {
      s.require(Features.calls)
      await s.open(target.uri)
      const prepared = await s.request<CallHierarchyItem[] | null>(LSP.CallHierarchyPrepareRequest.method, params(target))
      if (!prepared?.length) {
        const { path, line, column } = location(ctx.root, target)
        const label = target.signature || [path, line, column].join(':')
        throw new CommandError(State.unsupported, messages.unsupportedHierarchy + ' ' + label)
      }
      const result = []
      for (const item of prepared) {
        const calls = await s.request<(CallHierarchyIncomingCall | CallHierarchyOutgoingCall)[] | null>(direction, { item })
        for (const call of calls ?? []) {
          const next = 'from' in call ? call.from : call.to
          const at = { uri: next.uri, position: next.selectionRange.start }
          const resolved = next.uri.startsWith(Transport.file) && s.adapter.declarations ? await symbols.at(s, at) : undefined
          const node: Target = resolved ?? { ...at, kind: LSP.SemanticTokenTypes.method, servers: [s.id],
            signature: s.adapter.callLabel?.(next) ?? next.name, range: next.range }
          for (const range of call.fromRanges) {
            const site = { uri: incoming ? next.uri : item.uri, position: range.start }
            if (s.adapter.callSites && site.uri.startsWith(Transport.file)) {
              const cacheKey = s.id + site.uri
              const doc = await symbols.read(s, site.uri)
              if (doc && !positions.has(cacheKey)) positions.set(cacheKey, s.adapter.callSites(doc))
              const { start, end } = range
              const id = [start.line, start.character, end.line, end.character].join(':')
              site.position = positions.get(cacheKey)?.get(id) ?? start
            }
            if (incoming && !await symbols.confirm(s, target, site)) continue
            result.push({ node, site, servers: [s.id] })
          }
        }
      }
      return result
    }, path.length > 1)
    const rows: Edge[] = []
    for (const { node, site, servers } of merge(edges, e => key(e.site) + '/' + key(e.node))) {
      const cycle = path.includes(key(node))
      const boundary = !node.uri.startsWith(Transport.file) || !inProject(ctx.root, fileURLToPath(node.uri))
      const children = !cycle && !boundary && path.length < depth ? await visit(node, [...path, key(node)]) : []
      rows.push({ node: describe(ctx.root, node), site: location(ctx.root, site), servers, cycle, boundary, children })
    }
    return rows
  }
  return visit(root, [key(root)])
}

const callers = lookup(Cmd.callers, async (symbols, target, input) => ({
  declaration: describe(symbols.workspace.root, target), direction: Direction.incoming,
  edges: await calls(symbols, target, true, input.depth)
}))
const callees = lookup(Cmd.callees, async (symbols, target, input) => ({
  declaration: describe(symbols.workspace.root, target), direction: Direction.outgoing,
  edges: await calls(symbols, target, false, input.depth)
}))

const check: Handler<typeof Cmd.check> = async (ctx, { files }) => {
  if (ctx.engines.length > 1) {
    for (const { server } of ctx.engines) {
      const notice = provider(server).diagnosticCoverage
      if (notice && files.some(file => language(server, file))) ctx.notes.add(notice)
    }
  }
  const reports = await Promise.all(files.map(async file => {
    const uri = pathToFileURL(file).href
    return Promise.all(ctx.candidates(uri).map(async project => {
    const report: FileReport = { path: location(ctx.root, { uri, position: { line: 0, character: 0 } }).path,
      language: language(project.server, file), server: project.server.id }
    try {
      const diagnostics = await ctx.use(project, s => s.diagnose(uri))
      report.issues = diagnostics.map(d => ({
        location: location(ctx.root, { uri, position: d.range.start }), code: d.code,
        severity: Severity[d.severity ?? LSP.DiagnosticSeverity.Information],
        message: typeof d.message === 'string' ? d.message : d.message.value
      }))
    } catch (e) {
      ctx.problem(report.server, e)
      report.reason = errorText(e)
    }
    return report
    }))
  }))
  return { status: State.ok, data: { files: reports.flat() } }
}

const start: Handler<typeof Cmd.start> = async ctx => {
  const services = await ctx.map(ctx.engines, async s => [s.status()])
  return { status: State.ok, data: { services } }
}

const languages: Handler<typeof Cmd.languages> = async (ctx, { cwd, paths }) => ({
  status: State.ok, data: { projects: ctx.code.index.list(cwd, ctx.selector, paths) }
})

export const codeHandlers = { languages, refs, symbol, def, impl, source, check, callers, callees, start }
