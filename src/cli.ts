import { messages } from './messages.js'
import { Cmd, State } from './modules/code/contracts.js'
import { existsSync } from 'node:fs'
import { parseArgs } from 'node:util'
import { ancestors, socketPath } from './core/workspace.js'
import { errorText } from './core/dispatch.js'
import { invoke, sockets } from './core/transport.js'
import { registry } from './registry.js'
import { pkg } from './distribution.js'
import { activate, Management, manage } from './management.js'
import { presentManagement } from './cli/management.js'
import { present, Exit } from './cli/render.js'
import { parseLocation } from './cli/location.js'
import type { Invocation, Result } from './modules/code/contracts.js'

const { help } = messages

interface LocalRequest { action: Management, target?: string }

function parse(): Invocation | LocalRequest | undefined {
  const { values, positionals: [action, input] } = parseArgs({ allowPositionals: true, options: {
    server: { type: 'string' }, depth: { type: 'string', default: '1' }, changed: { type: 'boolean' },
    all: { type: 'boolean' }, json: { type: 'boolean' }, help: { type: 'boolean', short: 'h' }
  } })
  if (!action || action === 'help' || values.help) return
  const local = Object.values(Management).find(name => name === action)
  if (local) return { action: local, target: input }
  const command = Object.values(Cmd).find(name => name === action)
  if (!command || !Object.hasOwn(registry, command)) throw new Error(messages.unknownCommand + ' ' + action + '\n' + help)
  const server = values.server
  if (command === Cmd.languages) return { command, server, input: { cwd: process.cwd() } }
  if (command === Cmd.status || command === Cmd.stop || command === Cmd.start) return { command, server, input: {} }
  if (command === Cmd.check) {
    if (!values.changed) throw new Error(messages.changedRequired)
    return { command, server, input: { files: [] } }
  }
  if (!input) throw new Error(help)
  if (command === Cmd.symbol) return { command, server, input: { keyword: input } }
  const position = parseLocation(input)
  if (command === Cmd.def) {
    if (!position) throw new Error(messages.badPosition)
    return { command, server, input: { position } }
  }
  const target = position ? { position } : { symbol: input }
  if (command === Cmd.callers || command === Cmd.callees) {
    const depth = Number(values.depth)
    if (!Number.isInteger(depth) || depth < 1) throw new Error(messages.badDepth)
    return { command, server, input: { target, depth } }
  }
  return { command, server, input: { target } }
}

async function execute(req: Invocation): Promise<Result[]> {
  const cwd = process.cwd()
  const { command } = req
  if (command === Cmd.status || command === Cmd.stop) {
    const dirs = ancestors(cwd)
    const root = dirs.find(dir => existsSync(socketPath(dir))) ?? cwd
    const paths = process.argv.includes('--all') ? sockets() : [socketPath(root)]
    const replies = await Promise.all(paths.map(path => invoke<Result>(root, req, false, path)))
    return replies.flatMap(r => r ? [r] : [])
  }

  const { route } = await import('./modules/code/routing.js')
  return route(cwd, req)
}

const json = process.argv.includes('--json')
async function main() {
  if (process.argv.includes('--version')) {
    console.log(json ? JSON.stringify({ version: pkg.version }) : pkg.version)
    return Exit.ok
  }
  const request = parse()
  if (!request || !('action' in request) || request.action !== Management.uninstall && request.action !== Management.update) activate()
  if (!request) { console.log(json ? JSON.stringify({ help }) : help); return Exit.ok }
  if ('action' in request) return presentManagement(await manage(request.action, request.target), json)
  return present(request.command, await execute(request), json)
}
main().then(code => process.exitCode = code, error => {
  if (json) console.log(JSON.stringify({ code: Exit.failed, status: State.failed, message: errorText(error) }))
  else console.error('il · ' + errorText(error))
  process.exitCode = Exit.failed
})
