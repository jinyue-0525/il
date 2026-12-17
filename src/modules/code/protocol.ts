import { Level } from './contracts.js'
import { pkg } from '../../distribution.js'
import * as LSP from 'vscode-languageserver-protocol/node'

export const Features = {
  symbols: { key: 'workspaceSymbolProvider', method: LSP.WorkspaceSymbolRequest.method },
  outline: { key: 'documentSymbolProvider', method: LSP.DocumentSymbolRequest.method },
  refs: { key: 'referencesProvider', method: LSP.ReferencesRequest.method },
  def: { key: 'definitionProvider', method: LSP.DefinitionRequest.method },
  impl: { key: 'implementationProvider', method: LSP.ImplementationRequest.method },
  calls: { key: 'callHierarchyProvider', method: LSP.CallHierarchyPrepareRequest.method },
  check: { key: 'diagnosticProvider', method: LSP.DocumentDiagnosticRequest.method }
} as const
export type Feature = typeof Features[keyof typeof Features]

export const Progress = { method: '$/progress', begin: 'begin', end: 'end' } as const
export const Transport = { client: { name: 'il', version: pkg.version }, locale: 'en', file: 'file:' } as const
export const Timeout = { startup: 300_000, query: 90_000, diagnostics: 15_000, shutdown: 10_000 } as const
export const Severity = {
  [LSP.DiagnosticSeverity.Error]: Level.error,
  [LSP.DiagnosticSeverity.Warning]: Level.warning,
  [LSP.DiagnosticSeverity.Information]: Level.info,
  [LSP.DiagnosticSeverity.Hint]: Level.hint
} as const
