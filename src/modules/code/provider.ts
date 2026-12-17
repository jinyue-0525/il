import type { Origin, SymbolType } from './contracts.js'
import { globSync } from 'node:fs'
import type { Session } from './session.js'
import type { CallHierarchyItem, Location, WorkspaceSymbol, ClientCapabilities, Position, ProtocolConnection, Range, ServerCapabilities } from 'vscode-languageserver-protocol/node'

export interface ServerConfig {
  id: string
  package?: string
  version?: string
  autoInstall?: boolean
  filenames?: Record<string, string>
  diagnostics?: 'push' | 'pull' | 'none'
  excludeMethods?: string[]
  languages: Record<string, string>
  markers: string[]
  command: string[]
  settings?: Record<string, unknown>
  initializationOptions?: Record<string, unknown>
  env?: NodeJS.ProcessEnv
  readyProgress?: string
  readyDocument?: 'symbol' | 'diagnostic'
  documentFallback?: boolean
}

export interface Project {
  root: string
  server: ServerConfig
  key: string
  cache: string
  idleSeconds: number
  files?: Map<string, number>
  managedPath?: string
}

export interface Launch {
  command: string[]
  workspaceRoot?: string
  env?: NodeJS.ProcessEnv
  settings?: Record<string, unknown>
  initializationOptions?: Record<string, unknown>
  capabilities?: ClientCapabilities
}

export interface Source {
  text: string
  language: string
  origin: Origin
}

export interface Declaration {
  name: string
  signature: string
  kind: SymbolType
  position: Position
  range: Range
  parameters?: string[]
}

export interface SymbolQuery {
  query: string
  accept(symbol: WorkspaceSymbol, local: boolean): boolean
  match(declaration: Declaration, symbol: WorkspaceSymbol): boolean
  fields?(files: Map<string, number>): Promise<(Declaration & { uri: string })[]>
}

export type UsePeer = <T>(id: string, work: (session: Session) => Promise<T>) => Promise<T>

export interface LanguageServerProvider {
  root(dirs: string[], server: ServerConfig): string | undefined
  auxiliary?: boolean
  wholeFile?: string[]
  fileReferences?(uri: string, session: Session): Promise<Location[]>
  openFiles?(project: Project): string[]
  restart?(before: Project, after: Project): boolean
  prepare?(project: Project, servers: ServerConfig[]): Promise<void>
  launch(project: Project): Launch
  availability?(project: Project): string | undefined
  initialize?(connection: ProtocolConnection, fail: (message: string) => void, peer: UsePeer): Promise<void>
  readVirtual?(uri: string, connection: ProtocolConnection, capabilities: ServerCapabilities, project: Project): Promise<Source | undefined>
  declarations?(source: Source): Declaration[]
  extraDeclarations?(source: Source): Declaration[]
  callSites?(source: Source): Map<string, Position>
  validate?(uri: string, connection: ProtocolConnection): Promise<void>
  schemes?: string[]
  reads?: string[]
  coverage?: string
  diagnosticCoverage?: string
  symbolQuery?(input: string, fuzzy: boolean, owner: object): SymbolQuery
  callLabel?(item: CallHierarchyItem): string
  buildInputs?: string[]
  origin?(text: string): Origin
  serverPid?(project: Project): number | undefined
}

export const standard: LanguageServerProvider = {
  root: (dirs, server) => dirs.find(cwd => globSync(server.markers, { cwd }).length),
  launch: ({ server }) => server
}
