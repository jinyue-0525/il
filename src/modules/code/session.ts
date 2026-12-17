import { inProject, portablePath } from '../../core/platform.js'
import { documentKey, translateLocations, translateUri } from './points.js'
import { messages } from '../../messages.js'
import { Origin, State, ServiceState } from './contracts.js'
import { Features, type Feature, Transport, Timeout, Progress } from './protocol.js'
import * as LSP from 'vscode-languageserver-protocol/node'
// Workspace initialization and document sync adapted from ij-lsp-sbx-kit daemon.js. See NOTICE.
import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process'
import { EventEmitter, once } from 'node:events'
import { mkdirSync, readFileSync } from 'node:fs'
import { basename, extname, relative } from 'node:path'
import { pathToFileURL, fileURLToPath } from 'node:url'
import {
  CancellationTokenSource, createProtocolConnection, type Diagnostic, type InitializeResult, type ProtocolConnection,
  type PublishDiagnosticsParams, type ServerCapabilities, type FileEvent
} from 'vscode-languageserver-protocol/node'
import picomatch from 'picomatch'
import { CommandError } from '../../core/dispatch.js'
import type { Change } from './files.js'
import type { Service } from './contracts.js'
import { language, provider } from './projects.js'
import type { LanguageServerProvider, Project, Source, UsePeer } from './provider.js'

type Document = Source & { version: number }
export async function deadline<T>(work: Promise<T>, ms: number, message: string) {
  let timer: NodeJS.Timeout
  const timeout = new Promise<never>((_, reject) => { timer = setTimeout(() => reject(new CommandError(State.notReady, message)), ms) })
  return Promise.race([work, timeout]).finally(() => clearTimeout(timer))
}

export class Session {
  project: Project
  adapter: LanguageServerProvider
  process: ChildProcessWithoutNullStreams
  connection: ProtocolConnection
  capabilities: ServerCapabilities = {}
  private registrations = new Map<string, string>()
  private documents = new Map<string, Document>()
  private diagnostics = new Map<string, Diagnostic[]>()
  private published = new EventEmitter()
  signal?: AbortSignal
  reload = false
  private changes = new Map<string, Change>()
  private watchers = new Map<string, ((change: Change) => boolean)[]>()
  private revision = 0
  private ready: Promise<void>
  private failure?: Error
  private initialized = false
  private closing = false
  private readyMs?: number
  private started = Date.now()
  private readonly serverRoot: string
  lastUse = Date.now()

  constructor(project: Project, peer: UsePeer) {
    this.project = project
    this.adapter = provider(project.server)
    const unavailable = this.adapter.availability?.(project)
    if (unavailable) throw new Error(unavailable)
    mkdirSync(project.cache, { recursive: true })
    const { command, env, initializationOptions, settings, capabilities, workspaceRoot = project.root } = this.adapter.launch(project)
    this.serverRoot = workspaceRoot
    const child = this.process = spawn(command[0], command.slice(1), {
      cwd: workspaceRoot, env: { ...process.env, ...env }, stdio: 'pipe', windowsHide: true
    })
    child.stderr.resume()
    const connection = this.connection = createProtocolConnection(child.stdout, child.stdin, console)
    const rootUri = pathToFileURL(workspaceRoot).href
    const workspaceFolders = [{ uri: rootUri, name: basename(project.root) }]
    const failed = Promise.withResolvers<never>()
    const fail = (message: string) => {
      this.failure = new CommandError(State.notReady, message)
      failed.reject(this.failure)
    }
    child.on('error', err => fail(err.message))
    child.on('exit', (code, signal) => {
      if (!this.closing) fail(messages.serverExited + ' ' + (signal ?? code))
      connection.dispose()
    })
    connection.onRequest(LSP.WorkspaceFoldersRequest.method, () => workspaceFolders)
    connection.onRequest(LSP.ConfigurationRequest.method, params =>
      params.items.map(({ section }: { section?: string }) =>
        section ? section.split('.').reduce<unknown>((value, key) =>
          typeof value === 'object' && value !== null ? Reflect.get(value, key) : undefined, settings) ?? null : settings ?? {}))
    connection.onRequest(LSP.ApplyWorkspaceEditRequest.method, () => ({ applied: false }))
    connection.onRequest(LSP.ShowDocumentRequest.method, () => ({ success: false }))
    connection.onRequest(LSP.RegistrationRequest.method, ({ registrations }) => {
      for (const { id, method, registerOptions } of registrations) {
        this.registrations.set(id, method)
        if (method !== LSP.DidChangeWatchedFilesNotification.method) continue
        this.watchers.set(id, registerOptions.watchers.map(({ globPattern, kind = LSP.WatchKind.Create | LSP.WatchKind.Change | LSP.WatchKind.Delete }: {
          globPattern: string | { pattern: string, baseUri: string }, kind?: number
        }) => {
          const glob = typeof globPattern === 'string' ? globPattern : globPattern.pattern
          const base = typeof globPattern === 'string' ? project.root : fileURLToPath(globPattern.baseUri)
          const matches = picomatch(glob, { dot: true })
          return (event: Change) => Boolean(kind & (1 << (event.type - 1))) &&
            (matches(portablePath(relative(base, event.file))) || matches(portablePath(event.file)))
        }))
      }
      return null
    })
    connection.onRequest(LSP.UnregistrationRequest.method, ({ unregisterations }) => {
      for (const { id } of unregisterations) {
        this.registrations.delete(id)
        this.watchers.delete(id)
      }
      return null
    })
    for (const method of [LSP.WorkDoneProgressCreateRequest.method, LSP.ShowMessageRequest.method, LSP.DiagnosticRefreshRequest.method,
      LSP.CodeLensRefreshRequest.method, LSP.InlayHintRefreshRequest.method, LSP.SemanticTokensRefreshRequest.method]) {
      connection.onRequest(method, () => null)
    }
    connection.onNotification(LSP.PublishDiagnosticsNotification.method, (report: PublishDiagnosticsParams) => {
      const key = documentKey(translateUri(report.uri, workspaceRoot, project.root))
      const doc = this.documents.get(key)
      if (!doc || report.version != null && report.version < doc.version) return
      this.diagnostics.set(key, report.diagnostics)
      this.published.emit(key, report.diagnostics)
    })
    const token = project.server.readyProgress
    const imported = this.adapter.initialize?.(connection, fail, peer) ?? (token && new Promise<void>(done => {
      connection.onNotification(Progress.method, event => {
        if (event.token === token && event.value.kind === Progress.end) done()
      })
    }))
    connection.listen()
    const handshake = async () => {
      const result = await connection.sendRequest<InitializeResult>(LSP.InitializeRequest.method, {
        processId: process.pid, clientInfo: Transport.client, locale: Transport.locale,
        rootUri, rootPath: workspaceRoot, workspaceFolders, initializationOptions,
        capabilities: {
          general: { positionEncodings: [LSP.PositionEncodingKind.UTF16] },
          workspace: { configuration: true, workspaceFolders: true, applyEdit: false,
            symbol: {}, didChangeWatchedFiles: { dynamicRegistration: true }, diagnostics: { refreshSupport: true },
            textDocumentContent: {} },
          window: { workDoneProgress: true },
          textDocument: {
            synchronization: { didSave: true }, references: {}, implementation: { linkSupport: true },
            definition: { linkSupport: true }, documentSymbol: { hierarchicalDocumentSymbolSupport: true },
            callHierarchy: {}, diagnostic: { relatedDocumentSupport: true }, publishDiagnostics: { versionSupport: true }
          },
          ...capabilities
        }
      })
      this.capabilities = result.capabilities
      this.initialized = true
      await connection.sendNotification(LSP.InitializedNotification.method, {})
      if (settings) await connection.sendNotification(LSP.DidChangeConfigurationNotification.method, { settings })
      await imported
      const files = this.adapter.openFiles?.(project)
      if (files) for (const file of files) await this.open(pathToFileURL(file).href)
      if (project.server.readyDocument && this.supports(Features.outline)) {
        const file = project.files?.keys().next().value
        if (file) {
          const uri = pathToFileURL(file).href
          await this.open(uri)
          if (project.server.readyDocument === 'diagnostic') await this.diagnose(uri)
          else await this.request(LSP.DocumentSymbolRequest.method, { textDocument: { uri } })
        }
      }
      this.readyMs = Date.now() - this.started
    }
    this.ready = Promise.race([handshake(), failed.promise])
  }

  get id() { return this.project.server.id }
  get root() { return this.project.root }
  get exited() { return this.process.exitCode !== null || this.process.signalCode !== null || !this.process.pid }

  async wait() {
    if (this.failure) throw this.failure
    await deadline(this.ready, Timeout.startup, messages.notReady)
  }

  status(): Service {
    const pid = this.adapter.serverPid?.(this.project) ?? this.process.pid
    const state = this.closing ? ServiceState.stopping : this.failure ? ServiceState.failed : this.readyMs == null ? ServiceState.starting : ServiceState.ready
    const capabilities = Object.values(Features)
      .filter(feature => this.supports(feature) || this.initialized && feature === Features.check && this.adapter.validate)
      .map(feature => feature.key.slice(0, -'Provider'.length))
    if (this.diagnostics.size || this.project.server.diagnostics === 'push') {
      capabilities.push(LSP.PublishDiagnosticsNotification.method)
    }
    if (this.capabilities.workspace?.textDocumentContent) capabilities.push(LSP.TextDocumentContentRequest.method)
    return { id: this.id, root: this.root, pid, state, reason: this.failure?.message, readyMs: this.readyMs, capabilities }
  }

  cacheKey(uri: string) {
    return [this.project.key, this.started, this.revision, this.documents.get(documentKey(uri))?.version, documentKey(uri)].join(':')
  }

  supports({ key, method }: Feature) {
    if (this.project.server.excludeMethods?.includes(method)) return false
    return Boolean(this.capabilities[key]) || [...this.registrations.values()].includes(method)
  }

  require(feature: Feature) {
    if (!this.supports(feature)) throw new CommandError(State.unsupported, messages.unsupported + ' ' + feature.method)
  }

  async request<T>(method: string, params: unknown) {
    if (this.failure) throw this.failure
    this.signal?.throwIfAborted()
    const token = new CancellationTokenSource()
    const cancel = () => token.cancel()
    this.signal?.addEventListener('abort', cancel, { once: true })
    try {
      if (this.project.server.excludeMethods?.includes(method)) throw new CommandError(State.unsupported, messages.unsupported + ' ' + method)
      const outgoing = this.root === this.serverRoot ? params : structuredClone(params)
      translateLocations(outgoing, this.root, this.serverRoot)
      const response = this.connection.sendRequest<T>(method, outgoing, token.token)
      const value = await deadline(response, Timeout.query, method + ' ' + messages.queryTimeout)
      if (this.failure) throw this.failure
      translateLocations(value, this.serverRoot, this.root)
      return value
    } catch (error) {
      if (error instanceof LSP.ResponseError && error.code === LSP.ErrorCodes.MethodNotFound) {
        throw new CommandError(State.unsupported, messages.unsupported + ' ' + method)
      }
      throw error
    } finally {
      this.signal?.removeEventListener('abort', cancel)
      token.dispose()
    }
  }

  async open(uri: string) {
    if (!uri.startsWith(Transport.file)) return
    const file = fileURLToPath(uri)
    const languageId = language(this.project.server, file) ?? this.adapter.reads?.find(ext => ext === extname(file).slice(1))
    if (!languageId || !inProject(this.root, file)) return
    const text = readFileSync(file, 'utf8')
    const old = this.documents.get(documentKey(uri))
    if (old?.text === text) return
    const version = (old?.version ?? 0) + 1
    this.documents.set(documentKey(uri), { text, version, language: languageId, origin: Origin.project })
    this.diagnostics.delete(documentKey(uri))
    uri = translateUri(uri, this.root, this.serverRoot)
    if (!old) {
      await this.connection.sendNotification(LSP.DidOpenTextDocumentNotification.method, { textDocument: { uri, languageId, version, text } })
    } else {
      const lines = old.text.split('\n')
      const end = { line: lines.length - 1, character: lines[lines.length - 1].length }
      const sync = this.capabilities.textDocumentSync
      const incremental = (typeof sync === 'number' ? sync : sync?.change) === LSP.TextDocumentSyncKind.Incremental
      const range = incremental ? { start: { line: 0, character: 0 }, end } : undefined
      await this.connection.sendNotification(LSP.DidChangeTextDocumentNotification.method, {
        textDocument: { uri, version }, contentChanges: [{ range, text }]
      })
    }
  }

  changed(change: Change) {
    if (change.build && (this.adapter.buildInputs?.includes(basename(change.file)) ||
      picomatch(this.project.server.markers)(basename(change.file)))) {
      this.reload = true
      return
    }
    const source = language(this.project.server, change.file) || this.adapter.reads?.includes(extname(change.file).slice(1))
    if (!source && ![...this.watchers.values()].some(group => group.some(matches => matches(change)))) return
    this.changes.set(change.file, change)
  }

  async sync() {
    if (this.reload) throw new CommandError(State.notReady, messages.reimport)
    if (!this.changes.size) return
    const updates = [...this.changes.values()]
    const events: FileEvent[] = updates.map(({ file, type }) => ({ uri: pathToFileURL(file).href, type }))
    for (const { uri, type } of events) {
      if (type === LSP.FileChangeType.Deleted && this.documents.delete(documentKey(uri))) {
        this.diagnostics.delete(documentKey(uri))
        await this.connection.sendNotification(LSP.DidCloseTextDocumentNotification.method, {
          textDocument: { uri: translateUri(uri, this.root, this.serverRoot) }
        })
      }
    }
    const changes = events.map(({ uri, type }) => ({ uri: translateUri(uri, this.root, this.serverRoot), type }))
    await this.connection.sendNotification(LSP.DidChangeWatchedFilesNotification.method, { changes })
    for (const event of events) if (event.type !== LSP.FileChangeType.Deleted) await this.open(event.uri)
    this.revision++
    for (const change of updates) if (this.changes.get(change.file) === change) this.changes.delete(change.file)
  }

  async read(uri: string): Promise<Source | undefined> {
    if (!uri.startsWith(Transport.file)) {
      if (this.adapter.readVirtual) return this.adapter.readVirtual(uri, this.connection, this.capabilities, this.project)
      if (!this.capabilities.workspace?.textDocumentContent?.schemes.includes(uri.split(':')[0])) {
        throw new CommandError(State.unsupported, messages.unsupported + ' ' + LSP.TextDocumentContentRequest.method)
      }
      const { text } = await this.request<{ text: string }>(LSP.TextDocumentContentRequest.method, { uri })
      return { text, origin: Origin.dependency, language: extname(uri).slice(1) }
    }
    const file = fileURLToPath(uri)
    const text = this.documents.get(documentKey(uri))?.text ?? readFileSync(file, 'utf8')
    return {
      text, language: language(this.project.server, file) ?? extname(file).slice(1),
      origin: inProject(this.root, file) ? Origin.project : this.adapter.origin?.(text) ?? Origin.dependency
    }
  }

  async diagnose(uri: string) {
    await this.open(uri)
    if (this.supports(Features.check)) {
      const report = await this.request<{ items?: Diagnostic[] }>(LSP.DocumentDiagnosticRequest.method, { textDocument: { uri } })
      if (!report?.items) throw new Error(messages.missingDiagnostics)
      return report.items
    }
    if (this.project.server.diagnostics === 'none' || this.project.server.diagnostics === 'pull') {
      throw new CommandError(State.unsupported, messages.unsupported + ' ' + LSP.DocumentDiagnosticRequest.method)
    }
    if (this.adapter.validate) {
      this.diagnostics.delete(documentKey(uri))
      await this.adapter.validate(uri, this.connection)
    }
    const cached = this.diagnostics.get(documentKey(uri))
    if (cached) return cached
    const push = new Promise<Diagnostic[]>(resolve => this.published.once(documentKey(uri), resolve))
    return deadline(push, Timeout.diagnostics, messages.noPush)
  }

  async close() {
    this.closing = true
    if (this.exited) return
    if (!this.initialized) { this.process.kill(); return }
    const closed = once(this.process, 'exit')
    await deadline(this.connection.sendRequest(LSP.ShutdownRequest.method), Timeout.shutdown, messages.shutdownTimeout)
    await this.connection.sendNotification(LSP.ExitNotification.method)
    this.process.stdin.end()
    await deadline(closed, Timeout.shutdown, messages.exitTimeout)
  }
}
