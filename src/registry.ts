import { Cmd, State, CodeResource } from './modules/code/contracts.js'
import { CommandError, errorText, type RequestContext } from './core/dispatch.js'
import type { Code } from './modules/code/pool.js'
import type { CodeRequest } from './modules/code/context.js'
import type { Command, Input, Request, Outcome, Report } from './modules/code/contracts.js'

type Route<K extends Command> = (req: Request<K>, ctx: RequestContext) => Promise<Report<K>>
type CodeName = Exclude<Command, typeof Cmd.status | typeof Cmd.stop>
type CodeHandler<K extends CodeName> = (ctx: CodeRequest, input: Input<K>) => Promise<Outcome<K>>

function code<K extends CodeName>(command: K): Route<K> {
  return async (req, context) => {
    const { workspace } = context
    const [{ codeHandlers }, { CodeRequest }] = await Promise.all([
      import('./modules/code/commands.js'), import('./modules/code/context.js')
    ])
    let ctx: CodeRequest | undefined
    try {
      ctx = new CodeRequest(context, req)
      const handlers: { [C in CodeName]: CodeHandler<C> } = codeHandlers
      const output = await handlers[command](ctx, req.input)
      const status = ctx.problems.length ? State.partial : output.status
      return { ...output, command, status, root: ctx.root, notes: [...ctx.notes], problems: ctx.problems }
    } catch (e) {
      const problems = ctx?.problems ?? []
      if (!problems.length) problems.push({ status: e instanceof CommandError ? e.status : State.failed, message: errorText(e) })
      return { command, root: req.root ?? workspace.root, status: problems[0].status, problems, notes: [...ctx?.notes ?? []] }
    }
  }
}

export const registry: { [K in Command]: Route<K> } = {
  languages: code(Cmd.languages),
  refs: code(Cmd.refs),
  symbol: code(Cmd.symbol),
  def: code(Cmd.def),
  impl: code(Cmd.impl),
  source: code(Cmd.source),
  check: code(Cmd.check),
  callers: code(Cmd.callers),
  callees: code(Cmd.callees),
  start: code(Cmd.start),
  status: async ({ server }, { workspace }) => ({
    command: Cmd.status, root: workspace.root, status: State.ok,
    data: { services: workspace.get<Code>(CodeResource)?.status(server) ?? [] }
  }),
  stop: async ({ server }, { workspace }) => ({
    command: Cmd.stop, root: workspace.root, status: State.ok,
    data: { stopped: await workspace.get<Code>(CodeResource)?.stop(server) ?? [] }
  })
}
