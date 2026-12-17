import { Origin, type SymbolType } from '../contracts.js'
import { Languages, BuildInputs } from './jvm-config.js'
import { windows } from '../../../core/platform.js'
import { runtimeJdk } from './build.js'
import { delimiter, join } from 'node:path'
import { setImmediate } from 'node:timers/promises'
import { readFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'
import type { CallHierarchyItem, Position } from 'vscode-languageserver-protocol/node'
import type { Declaration, Source, SymbolQuery } from '../provider.js'
import type { SgNode, Pos } from '@ast-grep/napi'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
let parser: typeof import('@ast-grep/napi') | undefined
function parse(language: string, text: string) {
  if (!parser) {
    // The Windows grammars need the Visual C++ runtime from the provisioned JDK.
    if (windows) process.env.PATH += delimiter + join(runtimeJdk(), 'bin')
    const api: typeof import('@ast-grep/napi') = require('@ast-grep/napi')
    api.registerDynamicLanguage({ java: require('@ast-grep/lang-java'), kotlin: require('@ast-grep/lang-kotlin') })
    parser = api
  }
  return parser.parse(language, text)
}
const position = (p: Pos) => ({ line: p.line, character: p.column })
const child = (node: SgNode, ...kinds: string[]) => node.namedChildren().find(n => kinds.includes(String(n.kind())))

const types: Record<string, SymbolType> = {
  class_declaration: 'class', interface_declaration: 'interface', record_declaration: 'record',
  enum_declaration: 'enum', object_declaration: 'object', annotation_type_declaration: 'annotation'
}

const syntax = {
  identifier: 'simple_identifier', variable: 'variable_declarator', field: 'field_declaration',
  classParameter: 'class_parameter', enumConstant: 'enum_constant', property: 'property_declaration',
  constructor: 'constructor_declaration', method: 'method_declaration', function: 'function_declaration',
  variadic: 'spread_parameter', functionBody: 'function_body'
} as const
const callable = new Set<string>([syntax.method, syntax.constructor, syntax.function])
const containers = new Set([
  ...Object.keys(types), ...callable, syntax.variable, syntax.field, syntax.classParameter, syntax.enumConstant,
  syntax.property, 'class_body', 'interface_body', 'enum_body', 'enum_body_declarations', 'enum_class_body',
  'primary_constructor', 'class_parameters'
])
const identifiers = ['scoped_identifier', 'identifier']
const modifiers = new Set([syntax.identifier, 'modifiers', 'parameter_modifiers', 'type_modifiers', 'marker_annotation', 'annotation'])
const formalParameters = new Set(['formal_parameter', syntax.variadic, 'parameter'])

export function jvmDeclarations(source: Source) {
  const root = parse(source.language, source.text).root()
  const header = child(root, 'package_declaration', 'package_header')
  const pkg = header && child(header, ...identifiers)?.text()
  const imports = new Map<string, string>()
  for (const entry of root.namedChildren().flatMap(n => n.is('import_list') ? n.namedChildren() : [n])) {
    if (!entry.is('import_declaration') && !entry.is('import_header')) continue
    if (child(entry, 'asterisk', 'wildcard_import')) continue
    const path = child(entry, ...identifiers)?.text()
    if (path) imports.set(path.slice(path.lastIndexOf('.') + 1), path)
  }

  function parameter(node: SgNode) {
    const type = node.field('type') ?? node.namedChildren().find(n =>
      !modifiers.has(String(n.kind())))
    const text = type?.text() ?? node.text()
    const name = text.split(/[<\[?]/, 1)[0]
    return (imports.get(name) ?? name) + text.slice(name.length) + (node.is(syntax.variadic) ? '...' : '')
  }

  const declarations: Declaration[] = []
  function visit(node: SgNode, owner: string, local = false) {
    const key = String(node.kind())
    const type = types[key]
    const parent = node.parent()
    let kind = type
    let name = node.field('name') ?? child(node, 'type_identifier', syntax.identifier)
    let parameters: string[] | undefined
    let range = node.range()
    if (type) {
      if (node.children().some(n => n.is('interface'))) kind = 'interface'
    } else if (callable.has(key)) {
      kind = node.is(syntax.constructor) ? 'constructor' : owner && !local ? 'method' : 'function'
      const params = node.field('parameters') ?? child(node, 'function_value_parameters')
      parameters = params?.namedChildren()
        .filter(n => formalParameters.has(String(n.kind()))).map(parameter) ?? []
    } else if (node.is(syntax.variable) && parent?.is(syntax.field)) {
      range = parent.range()
      kind = 'field'
    } else if (node.is(syntax.enumConstant)) {
      kind = 'field'
    } else if (node.is(syntax.classParameter) && child(node, 'binding_pattern_kind')) {
      kind = 'property'
    } else if (node.is(syntax.property)) {
      const variable = child(node, 'variable_declaration')
      name = variable && child(variable, syntax.identifier)
      kind = 'property'
    }
    if (kind && name) {
      const short = name.text()
      const prefix = [pkg, owner].filter(Boolean).join('.')
      const separator = !prefix ? '' : type || !owner || local ? '.' : '#'
      const suffix = parameters ? '(' + parameters.join(',') + ')' : ''
      declarations.push({
        name: short, signature: prefix + separator + short + suffix, kind, parameters,
        position: position(name.range().start),
        range: { start: position(range.start), end: position(range.end) }
      })
      if (node.is(syntax.function)) {
        const body = child(node, syntax.functionBody)
        const scope = owner + (owner ? separator : '') + short + suffix
        for (const nested of body?.findAll({ rule: { kind: syntax.function } }) ?? []) {
          if (nested.ancestors().find(n => n.is(syntax.function))?.id() === node.id()) visit(nested, scope, true)
        }
      }
      if (!type) return
      owner = owner ? owner + '.' + short : short
    }
    for (const part of node.namedChildren()) {
      if (containers.has(String(part.kind()))) visit(part, owner)
    }
  }
  visit(root, '')
  return declarations
}

export function javaCallSites(source: Source) {
  const calls = new Map<string, Position>()
  const tree = parse(Languages.java, source.text).root()
  for (const node of tree.findAll({ rule: { kind: 'method_invocation' } })) {
    const name = node.field('name')
    if (!name) continue
    const { start, end } = node.range()
    calls.set([start.line, start.column, end.line, end.column].join(':'), position(name.range().start))
  }
  return calls
}

export function matchName(signature: string, query: string) {
  const split = query.indexOf('(')
  const base = split < 0 ? query : query.slice(0, split)
  const name = signature.split('(')[0]
  if (name !== base && !name.endsWith('.' + base) && !name.endsWith('#' + base)) return false
  if (split < 0) return true
  const compact = (text: string) => text.replaceAll(' ', '')
  const actual = compact(signature.slice(name.length))
  const expected = compact(query.slice(split))
  if (actual === expected) return true
  const simple = (sig: string) => sig.replace(/(?:[\p{L}_$][\p{L}\d_$]*\.)+([\p{L}_$][\p{L}\d_$]*)/gu, '$1')
  return simple(actual) === simple(expected) && (!actual.includes('.') || !expected.includes('.'))
}

const yieldIntervalMs = 16
const fields = new WeakMap<object, Map<string, { time: number, fields: Declaration[] }>>()

export const jvmAdapter = {
  declarations: jvmDeclarations,
  buildInputs: BuildInputs,
  callLabel: (item: CallHierarchyItem) => [item.detail, item.name].filter(Boolean).join('#'),
  symbolQuery(input: string, fuzzy: boolean): SymbolQuery {
    const [path, member] = input.split('(')[0].split('#')
    const query = path.slice(path.lastIndexOf('.') + 1)
    const keyword = fuzzy && !input.includes('(') && !input.includes('.')
    return {
      query,
      accept(sym, local) {
        if (!local && path.includes('.') && sym.containerName && sym.containerName + '.' + sym.name !== path) return false
        const name = sym.name.split('(')[0]
        return local && keyword && !member ? name.toLowerCase().includes(query.toLowerCase()) : name === query
      },
      match: (d, sym) => member ? matchName(d.signature, input) :
        d.name === sym.name.split('(')[0] && (keyword || matchName(d.signature, input))
    }
  }
}

export function javaQuery(input: string, fuzzy: boolean, owner: object): SymbolQuery {
  const plan = jvmAdapter.symbolQuery(input, fuzzy)
  if (input.includes('#')) return plan
  plan.fields = async files => {
    const index = fields.get(owner) ?? new Map<string, { time: number, fields: Declaration[] }>()
    fields.set(owner, index)
    const matches = []
    let nextYield = performance.now() + yieldIntervalMs
    for (const [file, time] of files) {
      if (!file.endsWith('.java')) continue
      let entry = index.get(file)
      if (entry?.time !== time) {
        if (performance.now() >= nextYield) {
          await setImmediate()
          nextYield = performance.now() + yieldIntervalMs
        }
        const declarations = jvmDeclarations({ text: readFileSync(file, 'utf8'), language: Languages.java, origin: Origin.project })
        entry = { time, fields: declarations.filter(d => d.kind === 'field') }
        index.set(file, entry)
      }
      for (const d of entry.fields) {
        if (fuzzy ? d.name.toLowerCase().includes(input.toLowerCase()) : matchName(d.signature, input)) {
          matches.push({ ...d, uri: pathToFileURL(file).href })
        }
      }
    }
    return matches
  }
  return plan
}
