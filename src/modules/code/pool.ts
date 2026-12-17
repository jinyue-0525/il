import type { Resource } from '../../core/workspace.js'
import type { Project } from './provider.js'
import type { Service } from './contracts.js'
import { inProject } from '../../core/platform.js'
import { messages } from '../../messages.js'
import { prepare } from './provision.js'
import { idleSeconds } from './projects.js'
import { Session } from './session.js'
import { FileIndex } from './files.js'

const msPerSecond = 1_000

class Slot {
  session?: Session
  pending = 0
  private tail = Promise.resolve()
  serial<T>(work: () => Promise<T>) {
    this.pending++
    const result = this.tail.then(work)
    const done = () => { this.pending-- }
    this.tail = result.then(done, done)
    return result
  }
  async close() {
    await this.session?.close()
    this.session = undefined
  }
}

export class Code implements Resource {
  private slots = new Map<string, Slot>()
  private expires = 0
  readonly index: FileIndex

  constructor(root: string) {
    this.index = new FileIndex(root, event => {
      for (const { session } of this.slots.values()) {
        if (session && inProject(session.root, event.file)) session.changed(event)
      }
    })
  }

  touch() { this.expires = Date.now() + idleSeconds * msPerSecond }

  get active() {
    return Date.now() < this.expires || [...this.slots.values()].some(slot => slot.pending || slot.session)
  }

  use<T>(project: Project, signal: AbortSignal, progress: (message: string) => void, run: (s: Session) => Promise<T>) {
    const slot = this.slots.get(project.key) ?? new Slot()
    this.slots.set(project.key, slot)
    return slot.serial(async () => {
      signal.throwIfAborted()
      this.index.flush()
      const current = slot.session
      if (current?.reload || current?.adapter.restart?.(current.project, project)) await slot.close()
      if (!slot.session || slot.session.exited) {
        const launch = await prepare(project, progress)
        progress(messages.starting + ' ' + project.server.id)
        slot.session = new Session(launch, async (id, work) => {
          const peer = this.index.projects.find(p => p.root === project.root && p.server.id === id)
          if (!peer) throw new Error(messages.disabled + ' ' + id)
          return this.use(peer, slot.session?.signal ?? signal, progress, work)
        })
      } else slot.session.project.files = project.files
      const session = slot.session
      session.signal = signal
      try {
        await session.wait()
        this.index.flush()
        await session.sync()
        signal.throwIfAborted()
        return await run(session)
      } finally {
        session.lastUse = Date.now()
        session.signal = undefined
      }
    })
  }

  status(id?: string): Service[] {
    return [...this.slots.values()].flatMap(({ session }) => session && (!id || session.id === id) ? [session.status()] : [])
  }

  async stop(id?: string) {
    if (!id) this.expires = 0
    const selected = [...this.slots.values()].filter(s => s.session && (!id || s.session.id === id))
    const names = selected.flatMap(s => s.session ? [s.session.id] : [])
    await Promise.all(selected.map(slot => slot.serial(() => slot.close())))
    return names
  }

  async reap() {
    await Promise.all([...this.slots.values()].map(async slot => {
      const s = slot.session
      if (!slot.pending && s && (s.exited || Date.now() - s.lastUse >= s.project.idleSeconds * msPerSecond)) {
        await slot.serial(() => slot.close())
      }
    }))
  }

  async dispose() {
    this.index.close()
    await this.stop()
  }
}
