export const CodeResource = 'code'
export const Origin = { project: 'project', dependency: 'dependency', decompiled: 'decompiled' } as const
export type Origin = typeof Origin[keyof typeof Origin]
export const Direction = { incoming: 'incoming', outgoing: 'outgoing' } as const
export const ServiceState = { starting: 'starting', ready: 'ready', failed: 'failed', stopping: 'stopping' } as const
export const Level = { error: 'error', warning: 'warning', info: 'info', hint: 'hint' } as const
export type Level = typeof Level[keyof typeof Level]
export type SymbolType = 'position' | 'symbol' | 'unknown' | 'file' | 'module' | 'namespace' | 'package' | 'class' | 'method' |
  'property' | 'field' | 'constructor' | 'enum' | 'interface' | 'function' | 'variable' | 'constant' | 'string' | 'number' |
  'boolean' | 'array' | 'object' | 'key' | 'null' | 'enumMember' | 'struct' | 'event' | 'operator' | 'typeParameter' |
  'record' | 'annotation'

export interface Place { path: string, line: number, column: number }
export interface SymbolResult {
  language?: string
  kind: SymbolType
  signature: string
  location: Place
  servers: string[]
}
export interface Reference { location: Place, text?: string, servers: string[] }
export interface Edge {
  node: SymbolResult
  site: Place
  servers: string[]
  cycle: boolean
  boundary: boolean
  children: Edge[]
}
export interface Issue { location: Place, severity: Level, message: string, code?: string | number }
export interface FileReport {
  path: string
  language: string
  server: string
  issues?: Issue[]
  reason?: string
}
export interface Service {
  id: string
  root: string
  pid?: number
  state: typeof ServiceState[keyof typeof ServiceState]
  readyMs?: number
  reason?: string
  capabilities: string[]
}

type Target = { symbol: string } | { position: Place }
type Lookup = { target: Target }
interface TargetResult { declaration: SymbolResult }
export interface DetectedProject {
  root: string
  server: string
  matches?: string[]
  marked: boolean
  languages: Record<string, number>
}
export interface CodeCommands {
  languages: { input: { cwd: string, paths?: string[] }, output: { projects: DetectedProject[] } }
  refs: { input: Lookup, output: TargetResult & { references: Reference[], fileCount: number } }
  symbol: { input: { keyword: string }, output: { symbols: SymbolResult[] } }
  impl: { input: Lookup, output: TargetResult & { implementations: SymbolResult[] } }
  def: { input: { position: Place }, output: { definitions: SymbolResult[] } }
  source: { input: Lookup, output: TargetResult & { origin?: Origin, text?: string } }
  check: { input: { files: string[] }, output: { files: FileReport[] } }
  callers: { input: Lookup & { depth: number }, output: TargetResult & { direction: typeof Direction.incoming, edges: Edge[] } }
  callees: { input: Lookup & { depth: number }, output: TargetResult & { direction: typeof Direction.outgoing, edges: Edge[] } }
  start: { input: Record<string, never>, output: { services: Service[] } }
  status: { input: Record<string, never>, output: { services: Service[] } }
  stop: { input: Record<string, never>, output: { stopped: string[] } }
}

export const Cmd = {
  refs: 'refs', symbol: 'symbol', impl: 'impl', def: 'def', source: 'source', check: 'check',
  callers: 'callers', callees: 'callees', start: 'start', status: 'status', stop: 'stop', languages: 'languages'
} as const satisfies { [K in keyof CodeCommands]: K }
export type Command = keyof CodeCommands
export type Input<K extends Command> = CodeCommands[K]['input']
export type Output<K extends Command> = CodeCommands[K]['output']
export type Request<K extends Command> = { command: K, input: Input<K>, server?: string, root?: string, engines?: string[] }
export type Invocation = { [K in Command]: Request<K> }[Command]
export const State = {
  ok: 'ok', empty: 'empty', ambiguous: 'ambiguous', partial: 'partial',
  unsupported: 'unsupported', notReady: 'not-ready', failed: 'failed'
} as const
export type State = typeof State[keyof typeof State]
export interface Problem { server?: string, status: State, message: string }
export interface Outcome<K extends Command> {
  status: State
  data?: Output<K>
  candidates?: SymbolResult[]
  notes?: string[]
  problems?: Problem[]
}
export type Report<K extends Command> = Outcome<K> & { command: K, root: string }
export type Result = { [K in Command]: Report<K> }[Command]
