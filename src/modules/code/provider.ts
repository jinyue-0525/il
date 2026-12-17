import type { Origin, SymbolType } from './contracts.js'
import { existsSync } from 'node:fs'
import { join } from 'node:path'
import type { CallHierarchyItem, WorkspaceSymbol, ClientCapabilities, Position, ProtocolConnection, Range, ServerCapabilities } from 'vscode-languageserver-protocol/node'

export interface ServerConfig {
  id: string
  languages: Record<string, string>
  markers: string[]
  command: string[]
  settings?: Record<string, unknown>
  initializationOptions?: Record<string, unknown>
  env?: Record<string, string>
  readyProgress?: string
}

export interface Project {
  root: string
  server: ServerConfig
  key: string
  cache: string
  idleSeconds: number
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

export interface LanguageServerProvider {
  root(dirs: string[], server: ServerConfig): string | undefined
  launch(project: Project): Launch
  availability?(project: Project): string | undefined
  initialize?(connection: ProtocolConnection, fail: (message: string) => void): Promise<void>
  readVirtual?(uri: string, connection: ProtocolConnection, capabilities: ServerCapabilities, project: Project): Promise<Source | undefined>
  declarations?(source: Source): Declaration[]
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
  root: (dirs, server) => dirs.find(dir => server.markers.some(file => existsSync(join(dir, file)))),
  launch: ({ server }) => server
}
