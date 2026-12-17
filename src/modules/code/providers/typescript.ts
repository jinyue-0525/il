import { existsSync } from 'node:fs'
import { extname, join, relative, sep } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { Lang, parse, type Pos } from '@ast-grep/napi'
import { ExecuteCommandRequest } from 'vscode-languageserver-protocol/node'
import { portablePath } from '../../../core/platform.js'
import { WebEngine } from '../languages.js'
import { vuePlugin } from '../packages/catalog.js'
import { ensurePackage } from '../packages/index.js'
import { standard, type Declaration, type LanguageServerProvider } from '../provider.js'

interface Plugin { name: string, location: string, languages: string[] }
interface Point { line: number, offset: number }
interface FileReference { file: string, start: Point, end: Point }
interface FileReferences { body: { refs: FileReference[] } }

const vue = 'vue'
const fileReferences = 'fileReferences'
export const tsserverRequest = 'typescript.tsserverRequest'
const configFiles = ['tsconfig.json', 'jsconfig.json']
const singleServer = 'never'
const sdk = 'node_modules/typescript/lib'
const runtime = '--import=' + new URL('./web-runtime.js', import.meta.url).href
const position = ({ line, offset }: Point) => ({ line: line - 1, character: offset - 1 })

const scriptKinds: Record<string, Declaration['kind']> = {
  function_declaration: 'function', method_definition: 'method', variable_declarator: 'variable',
  class_declaration: 'class', interface_declaration: 'interface', enum_declaration: 'enum',
  property_signature: 'property', type_alias_declaration: 'symbol'
}
const declarations = { rule: { any: Object.keys(scriptKinds).map(kind => ({ kind })) } }
const statements = new Set(['lexical_declaration', 'variable_declaration', 'export_statement'])

export const web: LanguageServerProvider = {
  ...standard,
  launch({ server, managedPath }) {
    return managedPath ? { ...server, env: { NODE_OPTIONS: runtime, ...server.env } } : server
  }
}

export const typescript: LanguageServerProvider = {
  ...web,
  wholeFile: [vue],
  async fileReferences(uri, connection) {
    const file = portablePath(fileURLToPath(uri))
    const { body } = await connection.sendRequest<FileReferences>(ExecuteCommandRequest.method, {
      command: tsserverRequest, arguments: [fileReferences, { file }]
    })
    return body.refs.map(({ file, start, end }) => ({
      uri: pathToFileURL(file).href, range: { start: position(start), end: position(end) }
    }))
  },
  async prepare(project, servers) {
    const { server, files, managedPath } = project
    const options = server.initializationOptions
    const companion = servers.find(s => s.id === WebEngine.vue)
    const plugins: Plugin[] = Array.isArray(options?.plugins) ? [...options.plugins] : []
    const withVue = companion && [...files?.keys() ?? []].some(file => file.endsWith('.' + vue))
    if (withVue && !plugins.some(p => p.name === vuePlugin)) {
      const { path } = await ensurePackage(companion.id, companion.version, companion.autoInstall)
      plugins.push({ name: vuePlugin, location: path, languages: [vue] })
    }
    project.server = { ...server, initializationOptions: {
      disableAutomaticTypingAcquisition: true,
      ...options, plugins,
      tsserver: Object.assign({ useSyntaxServer: singleServer, path: managedPath && join(managedPath, sdk) }, options?.tsserver)
    } }
  },
  openFiles({ root, files, server }) {
    const inputs = [...files?.keys() ?? []].filter(file => server.languages[extname(file).slice(1)])
    // Inferred projects have no file list. tsserver only discovers opened files and their imports.
    if (!configFiles.some(name => existsSync(join(root, name)))) return inputs
    const source = inputs.find(file => relative(root, file).startsWith('src' + sep) && !file.endsWith('.d.ts'))
    return source ? [source] : inputs.slice(0, 1)
  },
  extraDeclarations({ language, text }) {
    if (language !== vue) return []
    // Volar suppresses navtree children for virtual scripts. Recover only declaration spans.
    const blocks = parse(Lang.Html, text).root().namedChildren().filter(node => node.is('script_element'))
    return blocks.flatMap(block => {
      const script = block.namedChildren().find(node => node.is('raw_text'))
      if (!script) return []
      const origin = script.range().start
      const map = ({ line, column }: Pos) => ({
        line: origin.line + line, character: line ? column : origin.column + column
      })
      return parse(Lang.Tsx, script.text()).root().findAll(declarations).flatMap(node => {
        const id = node.field('name')
        if (!id) return []
        const name = id.text()
        const parent = node.parent()
        const { start, end } = (parent && statements.has(String(parent.kind())) ? parent : node).range()
        return [{ name, signature: name, kind: scriptKinds[String(node.kind())],
          position: map(id.range().start), range: { start: map(start), end: map(end) } }]
      })
    })
  }
}
