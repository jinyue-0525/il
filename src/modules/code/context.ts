import { Transport } from './protocol.js'
import { messages } from '../../messages.js'
import { Cmd, State, CodeResource } from './contracts.js'
import { extname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { CommandError, errorText, type RequestContext } from '../../core/dispatch.js'
import type { Project } from './provider.js'
import { language, provider } from './projects.js'
import type { Session } from './session.js'
import { Code } from './pool.js'
import { location, type Target } from './points.js'
import type { Command, Request, Problem, SymbolResult } from './contracts.js'

export class CodeRequest {
  readonly root: string
  readonly engines: Project[]
  readonly notes = new Set<string>()
  readonly problems: Problem[] = []
  readonly code: Code
  readonly signal: AbortSignal
  readonly selector?: string

  private progress: RequestContext['progress']

  constructor({ workspace, signal, progress }: RequestContext, request: Request<Command>) {
    this.root = request.root ?? workspace.root
    this.progress = progress
    this.signal = signal
    this.selector = request.server
    this.code = workspace.resource(CodeResource, () => new Code(workspace.root))
    this.code.touch()
    this.code.index.flush()
    this.engines = this.code.index.projects.filter(p => p.root === this.root && (!this.selector || this.selector === p.server.id) &&
      (!request.engines || request.engines.includes(p.server.id)))
    if (!this.engines.length && request.command !== Cmd.start && request.command !== Cmd.languages) throw new Error(messages.noSources + ' ' + this.root)
  }

  describe(target: Target): SymbolResult {
    const file = target.uri.startsWith(Transport.file) ? fileURLToPath(target.uri) : undefined
    const server = this.engines.find(p => target.servers.includes(p.server.id))?.server
    return { kind: target.kind, signature: target.signature, location: location(this.root, target),
      language: file && server ? language(server, file) : undefined, servers: target.servers }
  }

  candidates(uri: string, supplement = false) {
    const scheme = uri.split(':')[0]
    if (!uri.startsWith(Transport.file)) return this.engines.filter(p => provider(p.server).schemes?.includes(scheme))
    const file = fileURLToPath(uri)
    const primary = this.engines.filter(p => language(p.server, file))
    if (!supplement || this.selector) return primary
    return [...primary, ...this.engines.filter(p => !primary.includes(p) && provider(p.server).reads?.includes(extname(file).slice(1)))]
  }

  use<T>(project: Project, work: (s: Session) => Promise<T>) {
    return this.code.use(project, this.signal, this.progress, work)
  }

  problem(server: string, e: unknown) {
    const message = errorText(e)
    if (!this.problems.some(p => p.server === server && p.message === message)) {
      this.problems.push({ server, message, status: e instanceof CommandError ? e.status : State.failed })
    }
  }

  async map<T>(engines: Project[], query: (s: Session) => Promise<T[]>, branch = false) {
    if (!engines.length) throw new CommandError(State.unsupported, messages.noEngine)
    const results = await Promise.allSettled(engines.map(engine => this.use(engine, query)))
    const rows = results.flatMap((result, i) => {
      if (result.status === 'fulfilled') return result.value
      this.problem(engines[i].server.id, result.reason)
      return []
    })
    if (!branch && results.every(r => r.status === 'rejected')) throw results[0].reason
    return rows
  }

  coverage() {
    if (this.selector || this.engines.length <= 1) return
    for (const { server } of this.engines) {
      const note = provider(server).coverage
      if (note) this.notes.add(note)
    }
  }
}
