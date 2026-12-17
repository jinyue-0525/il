import { messages } from '../messages.js'
import type { Workspace } from './workspace.js'

export interface RequestContext {
  progress(message: string): void
  workspace: Workspace
  signal: AbortSignal
}

export class CommandError extends Error {
  readonly status: 'unsupported' | 'not-ready' | 'failed'
  constructor(status: CommandError['status'], message: string) {
    super(message)
    this.status = status
  }
}

export const errorText = (e: unknown) => e instanceof Error ? e.message : String(e)

type Route<I, R> = (request: I, ctx: RequestContext) => Promise<R>
type Routes<I extends { command: string }, R> = {
  [K in I['command']]: Route<Extract<I, { command: K }>, R>
}

export function dispatch<I extends { command: string }, R>(handlers: Routes<I, R>, request: I, ctx: RequestContext) {
  if (!Object.hasOwn(handlers, request.command)) throw new Error(messages.unknownCommand + ' ' + request.command)
  ctx.signal.throwIfAborted()
  const route = handlers[request.command as I['command']] as Route<I, R>
  return route(request, ctx)
}
