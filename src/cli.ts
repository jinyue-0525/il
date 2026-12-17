import { messages } from './messages.js'
import { Cmd, State } from './modules/code/contracts.js'
import { existsSync } from 'node:fs'
import { join, relative } from 'node:path'
import { parseArgs } from 'node:util'
import { ancestors, GitDirectory, socketPath } from './core/workspace.js'
import { errorText } from './core/dispatch.js'
import { invoke, sockets } from './core/transport.js'
import { registry } from './registry.js'
import { present, Exit } from './cli/render.js'
import type { FileReport, Invocation, Place, Result } from './modules/code/contracts.js'

const { help } = messages

function parse(): Invocation | undefined {
  const { values, positionals: [action, input] } = parseArgs({ allowPositionals: true, options: {
    server: { type: 'string' }, depth: { type: 'string', default: '1' }, changed: { type: 'boolean' },
    all: { type: 'boolean' }, json: { type: 'boolean' }, help: { type: 'boolean', short: 'h' }
  } })
  if (!action || action === 'help' || values.help) return
  const command = Object.values(Cmd).find(name => name === action)
  if (!command || !Object.hasOwn(registry, command)) throw new Error(messages.unknownCommand + ' ' + action + '\n' + help)
  const server = values.server
  if (command === Cmd.status || command === Cmd.stop || command === Cmd.start) return { command, server, input: {} }
  if (command === Cmd.check) {
    if (!values.changed) throw new Error(messages.changedRequired)
    return { command, server, input: { files: [] } }
  }
  if (!input) throw new Error(help)
  if (command === Cmd.symbol) return { command, server, input: { keyword: input } }
  const match = input.match(/^(.+):(\d+):(\d+)$/)
  let position: Place | undefined
  if (match) {
    const [, path, line, column] = match
    position = { path, line: Number(line), column: Number(column) }
  }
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
  const { command, server } = req
  if (command === Cmd.status || command === Cmd.stop) {
    const dirs = ancestors(cwd)
    const root = dirs.find(dir => existsSync(socketPath(dir))) ?? cwd
    const paths = process.argv.includes('--all') ? sockets() : [socketPath(root)]
    const replies = await Promise.all(paths.map(path => invoke<Result>(root, req, false, path)))
    return replies.flatMap(r => r ? [r] : [])
  }

  const { servers, projects, changedFiles, language, resolveFile } = await import('./modules/code/projects.js')
  if (server && !servers.some(s => s.id === server)) throw new Error(messages.disabled + ' ' + server)
  const run = async (root: string, task: Invocation): Promise<Result> => {
    try { return await invoke<Result>(root, task, true) }
    catch (e) { return { root, command, status: State.failed, problems: [{ server, status: State.failed, message: errorText(e) }] } }
  }
  if (req.command === Cmd.check) {
    const matches = changedFiles(cwd).flatMap(file => {
      const candidate = servers.find(s => (!server || s.id === server) && language(s, file))
      if (!candidate) return []
      const [project] = projects(cwd, server, file)
      const engine = project?.server ?? candidate
      return [{ root: project?.root, file, language: language(engine, file), server: engine.id }]
    })
    const groups = Map.groupBy(matches, m => m.root)
    const results = await Promise.all([...groups].map(async ([root, group]): Promise<Result> => {
      const result = root && await run(root, { ...req, input: { files: group.map(m => m.file) } })
      if (result && result.data) return result
      const reason = result ? result.problems?.[0].message : messages.noMarker
      const files: FileReport[] = group.map(m => ({
        path: relative(root ?? cwd, m.file), language: m.language, server: m.server, reason
      }))
      return { command: Cmd.check, root: root ?? cwd, status: State.partial, data: { files } }
    }))
    return results
  }
  const input = req.input
  const position = 'position' in input ? input.position : 'target' in input && 'position' in input.target ? input.target.position : undefined
  if (position) position.path = resolveFile(cwd, position.path, server)
  const roots = new Set(projects(cwd, server, position?.path).map(p => p.root))
  if (!roots.size && command === Cmd.start) roots.add(ancestors(cwd).find(dir => existsSync(join(dir, GitDirectory))) ?? cwd)
  if (!roots.size) throw new Error(messages.noProject + ' ' + (position?.path ?? cwd))
  return Promise.all([...roots].map(root => run(root, req)))
}

const json = process.argv.includes('--json')
async function main() {
  const request = parse()
  if (!request) { console.log(json ? JSON.stringify({ help }) : help); return Exit.ok }
  return present(request.command, await execute(request), json)
}
main().then(code => process.exitCode = code, error => {
  if (json) console.log(JSON.stringify({ code: Exit.failed, status: State.failed, message: errorText(error) }))
  else console.error('il · ' + errorText(error))
  process.exitCode = Exit.failed
})
