import { portablePath } from '../core/platform.js'
import { relative, resolve } from 'node:path'
import { messages } from '../messages.js'
import { formatLocation as at } from './location.js'
import {
  Cmd, Direction, Level, ServiceState, State,
  type Command, type Edge, type FileReport, type Result, type Service, type SymbolResult
} from '../modules/code/contracts.js'

export const Exit = { ok: 0, attention: 1, failed: 2 } as const
const indent = '  '
const divider = ' · '
const describe = (item: SymbolResult) => [item.kind, item.signature, at(item.location)].filter(Boolean).join(indent)

function service(s: Service) {
  let state: string
  switch (s.state) {
    case ServiceState.ready: state = messages.ready + ' ' + s.readyMs + 'ms'; break
    case ServiceState.starting: state = messages.starting; break
    case ServiceState.failed: state = s.reason ?? messages.failed; break
    case ServiceState.stopping: state = messages.stopping; break
  }
  return [s.id, 'PID ' + s.pid, state, s.capabilities.join(',')].join(indent)
}

function render(result: Result): string[] {
  if (result.candidates) return [messages.ambiguous, ...result.candidates.map(describe)]
  if (!result.data) return result.status === State.empty ? [messages.missing] : []
  switch (result.command) {
    case Cmd.languages:
      return result.data.projects.map(p => [portablePath(relative(process.cwd(), p.root)) || '.', p.server,
        Object.entries(p.languages).map(([lang, count]) => lang + ' ' + count).join(', ')].join(indent))
    case Cmd.symbol:
    case Cmd.def: {
      const items = result.command === Cmd.def ? result.data.definitions : result.data.symbols
      if (!items.length) return result.problems?.length ? [] : [messages.missing]
      return [...(result.status === State.ambiguous ? [messages.ambiguous] : []), ...items.map(describe)]
    }
    case Cmd.refs: {
      const { declaration, references, fileCount } = result.data
      const title = declaration.signature || at(declaration.location)
      const incomplete = !references.length && (result.problems?.length || result.notes?.length)
      const count = incomplete ? messages.noRefs : messages.counts(references.length, fileCount)
      return [title + divider + count, ...references.map(r => at(r.location) + indent + (r.text ?? messages.unavailable))]
    }
    case Cmd.impl: {
      const { implementations } = result.data
      return implementations.length ? implementations.map(describe) : [messages.noImplementation]
    }
    case Cmd.source: {
      const { origin, declaration, text } = result.data
      const header = [origin && messages.origin[origin], declaration.signature, at(declaration.location)]
      return [header.filter(Boolean).join(indent), ...(text ? [text] : [])]
    }
    case Cmd.callers:
    case Cmd.callees: {
      const { declaration, edges, direction } = result.data
      const arrows = { [Direction.incoming]: '← ', [Direction.outgoing]: '→ ' }
      const root = [declaration.signature, at(declaration.location)].filter(Boolean).join(indent)
      function branch(items: Edge[], depth: number): string[] {
        return items.flatMap(e => {
          const label = e.cycle ? ' ' + messages.cycle : e.boundary ? divider + messages.boundary : ''
          const line = indent.repeat(depth) + arrows[direction] + e.node.signature + indent + at(e.site) + label
          return [line, ...branch(e.children, depth + 1)]
        })
      }
      return [root, ...(edges.length ? branch(edges, 1) : [messages.noCalls])]
    }
    case Cmd.start: return result.data.services.length ? result.data.services.map(service) : [messages.noService]
    case Cmd.status: return [result.root, ...(result.data.services.length ? result.data.services.map(s =>
      (s.root && s.root !== result.root ? portablePath(relative(result.root, s.root)) + indent : '') + service(s)) : [messages.stopped])]
    case Cmd.stop: return [(result.data.stopped.length ? messages.stoppedNow : messages.stopped) + ' ' + result.root]
    case Cmd.check: return []
  }
}

function totals(files: FileReport[]) {
  const issues = new Map(files.flatMap(f => f.issues ?? []).map(d => [JSON.stringify(d), d])).values()
  const unique = [...issues]
  const checked = new Set(files.filter(f => f.issues).map(f => f.path)).size
  const unchecked = new Set(files.filter(f => !f.issues).map(f => f.path)).size
  return {
    checked, unchecked,
    errors: checked ? unique.filter(d => d.severity === Level.error).length : null,
    warnings: checked ? unique.filter(d => d.severity === Level.warning).length : null
  }
}

export function present(command: Command, results: Result[], json: boolean) {
  const files = results.flatMap(r => r.command === Cmd.check ? r.data?.files.map(f => ({
    ...f, path: portablePath(relative(process.cwd(), resolve(r.root, f.path)))
  })) ?? [] : [])
  const groups = Map.groupBy(files, f => f.language + divider + f.server)
  const summary = command === Cmd.check ? {
    ...totals(files),
    languages: [...groups.values()].map(group => ({ language: group[0].language, server: group[0].server, ...totals(group) }))
  } : undefined
  const codes = results.map(result => {
    switch (result.status) {
      case State.ok: return Exit.ok
      case State.ambiguous: return Exit.attention
      case State.empty: return !result.data || command === Cmd.symbol || command === Cmd.def ? Exit.attention : Exit.ok
      case State.partial:
      case State.unsupported:
      case State.notReady:
      case State.failed: return Exit.failed
    }
  })
  const code = Math.max(...codes, summary?.unchecked ? Exit.failed : summary?.errors ? Exit.attention : Exit.ok)
  if (json) {
    console.log(JSON.stringify({ command, code, results, summary }))
    return code
  }
  const lines = results.flatMap(render)
  if (summary) {
    lines.push(...files.flatMap(f => f.issues?.map(d =>
      [at({ ...d.location, path: f.path }), d.severity, d.message.replaceAll('\n', ' ')].join(indent)) ?? []))
    for (const group of summary.languages) {
      if (group.errors === null || group.warnings === null) continue
      const name = group.language[0].toUpperCase() + group.language.slice(1)
      lines.push(name + divider + group.server + indent + messages.summary(group.checked, group.errors, group.warnings))
    }
    for (const f of files) if (f.reason) lines.push([messages.skipped, f.path, f.server, f.reason].join(' '))
    if (summary.errors !== null && summary.warnings !== null) {
      lines.push(messages.total + ' ' + messages.summary(summary.checked, summary.errors, summary.warnings))
    }
    if (summary.unchecked) lines.push(messages.unfinished(summary.unchecked))
    if (!files.length && code === Exit.ok) lines.push(messages.noFiles)
  } else if (!results.length) lines.push(messages.stopped)
  if (lines.length) console.log(lines.join('\n'))
  for (const result of results) {
    for (const note of result.notes ?? []) console.error(messages.note + divider + note)
    for (const p of result.problems ?? []) {
      if (!files.some(f => f.reason === p.message && f.server === p.server)) console.error([p.server, p.message].filter(Boolean).join(divider))
    }
  }
  return code
}
