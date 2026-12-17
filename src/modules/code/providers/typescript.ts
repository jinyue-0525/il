import { existsSync } from 'node:fs'
import { createRequire } from 'node:module'
import { join, relative, sep } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import type { Pos } from '@ast-grep/napi'
import { ExecuteCommandRequest } from 'vscode-languageserver-protocol/node'
import { CommandError } from '../../../core/dispatch.js'
import { portablePath } from '../../../core/platform.js'
import { messages } from '../../../messages.js'
import { State } from '../contracts.js'
import { WebEngine } from '../languages.js'
import { vuePlugin } from '../packages/catalog.js'
import { ensurePackage } from '../packages/index.js'
import { standard, type Declaration, type LanguageServerProvider, type Project } from '../provider.js'
import type { Session } from '../session.js'

interface Plugin { name: string, location: string, languages: string[] }
interface Point { line: number, offset: number }
interface FileReference { file: string, start: Point, end: Point }
interface FileReferences { body: { refs: FileReference[] } }

const vue = 'vue'
const vueExtension = '.' + vue
const fileReferences = 'fileReferences'
const request = 'typescript.tsserverRequest'
const configFiles = ['tsconfig.json', 'jsconfig.json']
const singleServer = 'never'
const sdk = 'node_modules/typescript/lib'
const runtime = '--import=' + new URL('./web-runtime.js', import.meta.url).href
const position = ({ line, offset }: Point) => ({ line: line - 1, character: offset - 1 })
const hasVue = ({ files }: Project) => [...files?.keys() ?? []].some(file => file.endsWith(vueExtension))

const require = createRequire(import.meta.url)
const blockType = { script: 'script_element', style: 'style_element', content: 'raw_text' } as const
const scriptKinds: Record<string, Declaration['kind']> = {
  function_declaration: 'function', method_definition: 'method', variable_declarator: 'variable',
  class_declaration: 'class', interface_declaration: 'interface', enum_declaration: 'enum',
  property_signature: 'property', type_alias_declaration: 'symbol'
}
const declarations = { rule: { any: Object.keys(scriptKinds).map(kind => ({ kind })) } }
const rules = { rule: { kind: 'rule_set' } }
const statements = new Set(['lexical_declaration', 'variable_declaration', 'export_statement'])

export function tsserverRequest<T>(session: Session, command: string, args: unknown) {
  if (!session.capabilities.executeCommandProvider?.commands.includes(request)) {
    throw new CommandError(State.unsupported, messages.unsupported + ' ' + request)
  }
  return session.request<T>(ExecuteCommandRequest.method, { command: request, arguments: [command, args] })
}

export const web: LanguageServerProvider = {
  ...standard,
  launch({ server, managedPath }) {
    return managedPath ? { ...server, env: { NODE_OPTIONS: runtime, ...server.env } } : server
  }
}

export const typescript: LanguageServerProvider = {
  ...web,
  wholeFile: [vue],
  restart: (before, after) => before.files !== after.files && hasVue(before) !== hasVue(after),
  async fileReferences(uri, session) {
    const file = portablePath(fileURLToPath(uri))
    const { body } = await tsserverRequest<FileReferences>(session, fileReferences, { file })
    return body.refs.map(({ file, start, end }) => ({
      uri: pathToFileURL(file).href, range: { start: position(start), end: position(end) }
    }))
  },
  async prepare(project, servers) {
    const { server, managedPath } = project
    const options = server.initializationOptions
    const companion = servers.find(s => s.id === WebEngine.vue)
    const plugins: Plugin[] = Array.isArray(options?.plugins) ? [...options.plugins] : []
    if (companion && hasVue(project) && !plugins.some(p => p.name === vuePlugin)) {
      const { path } = await ensurePackage(companion.id, companion.version, companion.autoInstall)
      plugins.push({ name: vuePlugin, location: path, languages: [vue] })
    }
    project.server = { ...server, initializationOptions: {
      disableAutomaticTypingAcquisition: true,
      ...options, plugins,
      tsserver: Object.assign({ useSyntaxServer: singleServer, path: managedPath && join(managedPath, sdk) }, options?.tsserver)
    } }
  },
  openFiles({ root, files }) {
    const inputs = [...files?.keys() ?? []]
    // Inferred projects have no file list. tsserver only discovers opened files and their imports.
    if (!configFiles.some(name => existsSync(join(root, name)))) return inputs
    const source = inputs.find(file => relative(root, file).startsWith('src' + sep) && !file.endsWith('.d.ts'))
    return source ? [source] : inputs.slice(0, 1)
  },
  extraDeclarations({ language, text }) {
    if (language !== vue) return []
    // Volar suppresses navtree children for virtual scripts. Recover only declaration spans.
    const { Lang, parse }: typeof import('@ast-grep/napi') = require('@ast-grep/napi')
    return parse(Lang.Html, text).root().namedChildren().flatMap(block => {
      const style = block.is(blockType.style)
      if (!style && !block.is(blockType.script)) return []
      const body = block.namedChildren().find(node => node.is(blockType.content))
      if (!body) return []
      const origin = body.range().start
      const map = ({ line, column }: Pos) => ({
        line: origin.line + line, character: line ? column : origin.column + column
      })
      const syntax = parse(style ? Lang.Css : Lang.Tsx, body.text()).root()
      return syntax.findAll(style ? rules : declarations).flatMap(node => {
        const id = style ? node.namedChildren().find(c => c.is('selectors')) : node.field('name')
        if (!id) return []
        const name = id.text()
        const parent = node.parent()
        const { start, end } = (parent && statements.has(String(parent.kind())) ? parent : node).range()
        return [{ name, signature: name, kind: style ? 'symbol' : scriptKinds[String(node.kind())],
          position: map(id.range().start), range: { start: map(start), end: map(end) } }]
      })
    })
  }
}
