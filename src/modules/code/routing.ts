import { dirname, relative } from 'node:path'
import { portablePath } from '../../core/platform.js'
import { errorText } from '../../core/dispatch.js'
import { invoke } from '../../core/transport.js'
import { messages } from '../../messages.js'
import { Cmd, State, type DetectedProject, type FileReport, type Invocation, type Report, type Result } from './contracts.js'
import { ignored } from './files.js'
import { changedFiles, isVirtual, language, provider, resolveFile, servers, workspaceRoot } from './projects.js'

const secondary = new Set(['json', 'jsonc', 'yaml', 'xml', 'html', 'css', 'scss', 'less', 'shellscript', 'sql'])
const jvm = new Set(['java', 'kotlin'])
const primary = (p: DetectedProject) => Object.keys(p.languages).some(l => !secondary.has(l))
const service = (p: DetectedProject) => servers.find(s => s.id === p.server)

export async function discover(root: string, cwd: string, server?: string, paths?: string[]) {
  return invoke<Report<typeof Cmd.languages>>(root, { command: Cmd.languages, server, input: { cwd, paths } }, true)
}

export async function route(cwd: string, req: Invocation): Promise<Result[]> {
  const { command, server, input } = req
  if (server && !servers.some(s => s.id === server)) throw new Error(messages.disabled + ' ' + server)
  const position = 'position' in input ? input.position : 'target' in input && 'position' in input.target ? input.target.position : undefined
  if (position) position.path = resolveFile(cwd, position.path)
  const local = position && !isVirtual(position.path) ? position.path : undefined
  const workspace = workspaceRoot(local ? dirname(local) : cwd)
  const paths = command === Cmd.check ? changedFiles(cwd).filter(file => !ignored(portablePath(relative(workspace, file)))) : local ? [local] : undefined
  if (paths && !paths.length) return []
  const found = await discover(workspace, paths ? workspace : cwd, server, paths)
  if (!found.data || command === Cmd.languages) return [found]
  let selected = found.data.projects
  if (paths) {
    const related = selected.filter(p => p.matches?.length)
    selected = selected.filter(p => related.includes(p) || local && related.some(r => r.root === p.root &&
      Object.keys(r.languages).some(l => jvm.has(l))) && Object.keys(p.languages).some(l => jvm.has(l)))
  } else if (position) {
    const scheme = position.path.split(':')[0]
    selected = selected.filter(p => {
      const config = service(p)
      return config && provider(config).schemes?.includes(scheme)
    })
  } else if (command !== Cmd.start) {
    if (!server && selected.some(primary)) selected = selected.filter(primary)
    const localRoots = selected.filter(p => p.marked && p.root === workspace)
    if (localRoots.length) selected = localRoots
    const name = 'target' in input && 'symbol' in input.target ? input.target.symbol : undefined
    const java = selected.filter(p => Object.keys(p.languages).some(l => jvm.has(l)))
    if (name?.includes('#') && java.length) selected = java
  }
  if (!server && command !== Cmd.def && command !== Cmd.check && command !== Cmd.start &&
    !(local && command === Cmd.refs)) {
    selected = selected.filter(p => {
      const config = service(p)
      return config && !provider(config).auxiliary
    })
  }
  const groups = Map.groupBy(selected, p => p.root)
  const reports: Result[] = await Promise.all([...groups].map(async ([root, group]): Promise<Result> => {
    const task = { ...req, root, engines: group.map(p => p.server) }
    if (task.command === Cmd.check) task.input = { files: [...new Set(group.flatMap(p => p.matches ?? []))] }
    try { return await invoke<Result>(workspace, task, true) }
    catch (e) { return { root, command, status: State.failed, problems: [{ server, status: State.failed, message: errorText(e) }] } }
  }))
  if (command === Cmd.check && paths) {
    const covered = new Set(selected.flatMap(p => p.matches ?? []))
    const files: FileReport[] = paths.flatMap(file => {
      if (covered.has(file)) return []
      const candidate = servers.find(s => (!server || s.id === server) && language(s, file))
      return candidate ? [{ path: portablePath(relative(workspace, file)), server: candidate.id,
        language: language(candidate, file), reason: messages.noMarker }] : []
    })
    if (files.length) reports.push({ root: workspace, command, data: { files }, status: State.partial })
  } else if (!reports.length) throw new Error(messages.noProject + ' ' + (position?.path ?? cwd))
  return reports
}
