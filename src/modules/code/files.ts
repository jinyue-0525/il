import { portablePath } from '../../core/platform.js'
import { FileChangeType } from 'vscode-languageserver-protocol/node'
import { execFileSync } from 'node:child_process'
import { existsSync, globSync, statSync, watch, type FSWatcher } from 'node:fs'
import { basename, extname, join, relative, sep } from 'node:path'
import { ancestors, GitDirectory } from '../../core/workspace.js'
import { servers, provider, gitBufferBytes } from './projects.js'

const inputs = [...new Set(servers.flatMap(s => provider(s).buildInputs ?? []))]
const extensions = [...new Set(servers.flatMap(s => Object.keys(s.languages)))]

const ignored = (name: string) => {
  const file = portablePath(name)
  const dirs = file.split('/src/')[0].split('/')
  return !file.startsWith('src/') && dirs.some(dir => [GitDirectory, 'build', 'target', 'node_modules', '.gradle', '.idea'].includes(dir))
}

function inventory(root: string) {
  const git = ancestors(root).some(dir => existsSync(join(dir, GitDirectory)))
  const files = git ? execFileSync('git', ['ls-files', '--cached', '--others', '--exclude-standard', '-z', '--',
    ...extensions.map(ext => '*.' + ext), ...inputs, ...inputs.map(name => '*/' + name)],
    { cwd: root, encoding: 'utf8', maxBuffer: gitBufferBytes }).split('\0').filter(Boolean)
    : globSync([...extensions.map(ext => '**/*.' + ext), ...inputs.map(name => '**/' + name)],
      { cwd: root, exclude: ['**/target/**', '**/build/**', '**/node_modules/**'] })
  return files.filter(f => !ignored(f))
}

export interface Change { file: string, type: FileChangeType, build: boolean }

export class FileIndex {
  readonly files = new Map<string, number>()
  private times = new Map<string, number>()
  private counts = new Map<string, number>()
  private dirty = new Set<string>()
  private watcher: FSWatcher
  private root: string
  private emit: (event: Change) => void

  constructor(root: string, emit: (event: Change) => void) {
    this.root = root
    this.emit = emit
    this.watcher = watch(root, { recursive: true, persistent: false }, (_, name) => {
      if (name && !ignored(name)) this.dirty.add(join(root, name))
    })
    for (const name of inventory(root)) {
      const file = join(root, name)
      const stat = statSync(file, { throwIfNoEntry: false })
      if (stat?.isFile()) this.update(file, stat.mtimeMs, false)
    }
  }

  has(ext: string) { return (this.counts.get(ext) ?? 0) > 0 }
  close() { this.watcher.close() }

  private update(file: string, time: number | undefined, notify = true) {
    const previous = this.times.get(file)
    if (previous === time && previous !== undefined) return
    if (time !== undefined) this.times.set(file, time)
    else this.times.delete(file)
    const ext = extname(file).slice(1)
    if (extensions.includes(ext)) {
      const before = this.files.has(file)
      if (time !== undefined) this.files.set(file, time)
      else this.files.delete(file)
      const delta = Number(this.files.has(file)) - Number(before)
      this.counts.set(ext, (this.counts.get(ext) ?? 0) + delta)
    }
    if (notify) this.emit({ file, type: time === undefined ? FileChangeType.Deleted : previous === undefined ? FileChangeType.Created : FileChangeType.Changed, build: inputs.includes(basename(file)) })
  }

  flush() {
    for (const file of this.dirty) {
      const stat = statSync(file, { throwIfNoEntry: false })
      if (stat?.isDirectory()) {
        for (const name of globSync([...extensions.map(ext => '**/*.' + ext), ...inputs.map(name => '**/' + name)], { cwd: file })) {
          const path = join(file, name)
          if (!ignored(relative(this.root, path))) this.dirty.add(path)
        }
      } else {
        if (!stat && !this.times.has(file) && !extname(file)) {
          for (const path of this.times.keys()) if (path.startsWith(file + sep)) this.dirty.add(path)
        }
        this.update(file, stat?.mtimeMs)
      }
    }
    this.dirty.clear()
  }
}
