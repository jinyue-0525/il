import { inProject, portablePath } from '../../core/platform.js'
import { FileChangeType } from 'vscode-languageserver-protocol/node'
import { execFileSync } from 'node:child_process'
import { existsSync, globSync, statSync, watch, type FSWatcher } from 'node:fs'
import { basename, dirname, join, relative, sep } from 'node:path'
import picomatch from 'picomatch'
import { GitDirectory } from '../../core/workspace.js'
import { servers, provider, gitBufferBytes, project, language } from './projects.js'
import { standard, type Project } from './provider.js'
import { BuildInputs } from './providers/jvm-config.js'
import type { DetectedProject } from './contracts.js'

const inputs = [...new Set(servers.flatMap(s => [...s.markers, ...provider(s).buildInputs ?? []]))]
const names = [...new Set(servers.flatMap(s => Object.keys(s.filenames ?? {})))]
const extensions = [...new Set(servers.flatMap(s => Object.keys(s.languages)))]
const patterns = [...extensions.map(ext => '*.' + ext), ...names, ...inputs]
const relevant = picomatch(patterns, { dot: true })
const buildInput = picomatch(inputs, { dot: true })
const excluded = [GitDirectory, 'build', 'target', 'node_modules', 'dist', 'vendor', 'out', 'coverage',
  '.gradle', '.idea', '.venv', 'venv', '__pycache__', '.next', '.nuxt', 'bin/Debug', 'obj/Debug']
export const ignored = picomatch(excluded.map(name => '**/' + name + '{,/**}'), { dot: true })
const markers = new Map(servers.map(s => [s.id, picomatch(s.markers, { dot: true })]))
const gitOptions = { encoding: 'utf8', maxBuffer: gitBufferBytes, windowsHide: true } as const

export interface Change { file: string, type: FileChangeType, build: boolean }
interface Group { project: Project, info: DetectedProject }

export class FileIndex {
  private times = new Map<string, number>()
  private dirty = new Set<string>()
  private watcher: FSWatcher
  private root: string
  private git: boolean
  private emit: (event: Change) => void
  private groups?: Map<string, Group>

  constructor(root: string, emit: (event: Change) => void) {
    this.root = root
    this.git = existsSync(join(root, GitDirectory))
    this.emit = emit
    this.watcher = watch(root, { recursive: true, persistent: false }, (_, name) => {
      if (name && !ignored(portablePath(name))) this.dirty.add(join(root, name))
    })
    for (const file of this.inventory(root)) {
      const stat = statSync(file, { throwIfNoEntry: false })
      if (stat?.isFile()) this.times.set(file, stat.mtimeMs)
    }
  }

  private inventory(cwd: string) {
    const files = this.git
      ? execFileSync('git', ['ls-files', '--cached', '--others', '--exclude-standard', '-z'], { cwd, ...gitOptions }).split('\0')
      : globSync(patterns.map(name => '**/' + name), { cwd, exclude: excluded.map(name => '**/' + name + '/**') })
    return files.filter(f => relevant(basename(f)) && !ignored(portablePath(f))).map(f => join(cwd, f))
  }

  private discover() {
    const groups = new Map<string, Group>()
    const roots = new Map<string, Set<string>>()
    for (const file of this.times.keys()) {
      const name = basename(file)
      if (!buildInput(name)) continue
      for (const [id, match] of markers) {
        if (!match(name)) continue
        const dirs = roots.get(id) ?? new Set()
        dirs.add(dirname(file))
        roots.set(id, dirs)
      }
    }

    for (const server of servers) {
      const cache = new Map<string, string>()
      const adapter = provider(server)
      const candidates = roots.get(server.id)
      for (const [file, time] of this.times) {
        const lang = language(server, file)
        if (!lang || BuildInputs.includes(basename(file)) && file.endsWith('.kts')) continue
        const dir = dirname(file)
        let root = cache.get(dir)
        if (!root) {
          const dirs = []
          for (let path = dir; ; path = dirname(path)) {
            if (candidates?.has(path)) dirs.push(path)
            if (path === this.root) break
          }
          root = (adapter.root === standard.root ? dirs[0] : adapter.root(dirs, server)) ?? this.root
          cache.set(dir, root)
        }
        const id = server.id + '\0' + root
        const group: Group = groups.get(id) ?? { project: { ...project(root, server), files: new Map() },
          info: { root, server: server.id, marked: candidates?.has(root) ?? false, languages: {} } }
        group.project.files?.set(file, time)
        const counts = group.info.languages
        counts[lang] = (counts[lang] ?? 0) + 1
        groups.set(id, group)
      }
    }
    return groups
  }

  get projects() {
    this.groups ??= this.discover()
    return [...this.groups.values()].map(g => g.project)
  }

  list(cwd: string, id?: string, paths?: string[]) {
    this.groups ??= this.discover()
    return [...this.groups.values()].filter(({ project: p }) => (!id || p.server.id === id) &&
      (inProject(cwd, p.root) || inProject(p.root, cwd) && [...p.files?.keys() ?? []].some(file => inProject(cwd, file))))
      .map(g => paths ? { ...g.info, matches: paths.filter(path => g.project.files?.has(path)) } : g.info)
  }

  close() { this.watcher.close() }

  flush() {
    if (!this.dirty.size) return
    const files = new Map<string, number | undefined>()
    for (const file of this.dirty) {
      const stat = statSync(file, { throwIfNoEntry: false })
      if (stat?.isDirectory()) {
        for (const path of this.inventory(file)) this.dirty.add(path)
      } else if (relevant(basename(file))) {
        if (stat?.mtimeMs !== this.times.get(file)) files.set(file, stat?.mtimeMs)
      } else if (!stat) {
        for (const path of this.times.keys()) if (path.startsWith(file + sep)) files.set(path, undefined)
      }
    }
    this.dirty.clear()
    const added = [...files.keys()].filter(file => !this.times.has(file))
    if (this.git && added.length) {
      const listed = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', '--',
        ...added.map(file => relative(this.root, file))], { cwd: this.root, ...gitOptions })
      const allowed = new Set(listed.split('\0').map(name => join(this.root, name)))
      for (const file of added) if (!allowed.has(file)) files.delete(file)
    }
    for (const [file, time] of files) {
      const existed = this.times.has(file)
      const build = buildInput(basename(file))
      if (time === undefined) this.times.delete(file)
      else this.times.set(file, time)
      if (build || !existed || time === undefined) this.groups = undefined
      else this.groups?.forEach(({ project }) => { if (project.files?.has(file)) project.files.set(file, time) })
      this.emit({ file, build, type: time === undefined ? FileChangeType.Deleted : existed ? FileChangeType.Changed : FileChangeType.Created })
    }
  }
}
