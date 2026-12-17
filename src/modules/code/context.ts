import { Transport } from './protocol.js'
import { messages } from '../../messages.js'
import { Cmd, State, CodeResource } from './contracts.js'
import { extname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { CommandError, errorText, type RequestContext } from '../../core/dispatch.js'
import type { Project } from './provider.js'
import { language, projects, provider } from './projects.js'
import type { Session } from './session.js'
import { Code } from './pool.js'
import type { Command, Request, Problem } from './contracts.js'

export class CodeRequest {
  readonly root: string
  readonly engines: Project[]
  readonly notes = new Set<string>()
  readonly problems: Problem[] = []
  readonly code: Code
  readonly signal: AbortSignal
  readonly selector?: string

  constructor({ workspace, signal }: RequestContext, request: Request<Command>) {
    this.root = workspace.root
    this.signal = signal
    this.selector = request.server
    this.code = workspace.resource(CodeResource, () => new Code(this.root))
    this.code.index.flush()
    const input = request.input
    const paths = 'files' in input ? input.files : 'position' in input ? [input.position.path] :
      'target' in input && 'position' in input.target ? [input.target.position.path] : []
    this.engines = projects(this.root, this.selector).filter(p => p.root === this.root &&
      (this.selector || paths.some(f => language(p.server, f)) ||
        Object.keys(p.server.languages).some(ext => this.code.index.has(ext))))
    if (!this.engines.length && request.command !== Cmd.start) throw new Error(messages.noSources + ' ' + this.root)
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
    return this.code.use(project, this.signal, work)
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
