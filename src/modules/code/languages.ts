import type { ServerConfig } from './provider.js'

export const WebEngine = { typescript: 'typescript-language-server', vue: 'vue-language-server' } as const
const webMarkers = ['tsconfig.json', 'jsconfig.json', 'package.json', 'vite.config.ts', 'vite.config.js', 'pnpm-workspace.yaml']
const stdio = '--stdio'
const rust = 'rust-analyzer'
const lua = 'lua-language-server'
const yaml = 'yaml-language-server'
const bash = 'bash-language-server'
const jsonConfig = 'jsonc'
const goModule = 'go.mod'
const goWorkspace = 'go.work'
const cache = '${cache}'
const rustOptions = {
  cargo: { buildScripts: { enable: false } },
  procMacro: { enable: false },
  checkOnSave: false,
  workspace: { symbol: { search: { kind: 'all_symbols' } } }
}

const registry: Record<string, Omit<ServerConfig, 'id' | 'package'>> = {
  [WebEngine.typescript]: {
    languages: {
      ts: 'typescript', mts: 'typescript', cts: 'typescript', tsx: 'typescriptreact',
      js: 'javascript', mjs: 'javascript', cjs: 'javascript', jsx: 'javascriptreact', vue: 'vue'
    },
    markers: webMarkers,
    command: [WebEngine.typescript, stdio],
    diagnostics: 'push'
  },
  [WebEngine.vue]: {
    languages: { vue: 'vue' },
    markers: webMarkers,
    command: [WebEngine.vue, stdio]
  },
  pyright: {
    languages: { py: 'python', pyi: 'python', pyw: 'python' },
    markers: ['pyrightconfig.json', 'pyproject.toml', 'setup.py', 'setup.cfg', 'requirements.txt', 'Pipfile'],
    command: ['pyright-langserver', stdio],
    readyDocument: 'diagnostic',
    settings: { python: { analysis: { autoSearchPaths: true, diagnosticMode: 'openFilesOnly' } } },
    diagnostics: 'push'
  },
  gopls: {
    languages: { go: 'go' },
    filenames: { [goModule]: 'gomod', [goWorkspace]: 'gowork' },
    markers: [goWorkspace, goModule],
    command: ['gopls'],
    diagnostics: 'push'
  },
  [rust]: {
    languages: { rs: 'rust' },
    markers: ['Cargo.toml', 'Cargo.lock', 'rust-project.json'],
    command: [rust],
    env: { CARGO_RESOLVER_LOCKFILE_PATH: cache + '/Cargo.lock', CARGO_TARGET_DIR: cache + '/target' },
    readyProgress: 'rustAnalyzer/cachePriming',
    initializationOptions: rustOptions,
    settings: { [rust]: rustOptions }
  },
  clangd: {
    documentFallback: true,
    languages: {
      c: 'c', h: 'c', cc: 'cpp', cpp: 'cpp', cxx: 'cpp', 'c++': 'cpp', cppm: 'cpp',
      hh: 'cpp', hpp: 'cpp', hxx: 'cpp', 'h++': 'cpp', ipp: 'cpp', inl: 'cpp'
    },
    markers: ['compile_commands.json', 'compile_flags.txt', '.clangd', 'CMakeLists.txt', 'meson.build', 'Makefile'],
    command: ['clangd', '--background-index', '--log=error'],
    readyDocument: 'symbol',
    diagnostics: 'push'
  },
  'csharp-language-server': {
    languages: { cs: 'csharp' },
    markers: ['*.sln', '*.slnx', '*.csproj'],
    command: ['csharp-ls'],
    env: { ArtifactsPath: cache }
  },
  'html-lsp': {
    languages: { html: 'html', htm: 'html' },
    markers: ['package.json'],
    command: ['vscode-html-language-server', stdio],
    initializationOptions: { embeddedLanguages: { css: true, javascript: true } }
  },
  'css-lsp': {
    languages: { css: 'css', scss: 'scss', less: 'less' },
    markers: ['package.json'],
    command: ['vscode-css-language-server', stdio]
  },
  'json-lsp': {
    languages: { json: 'json', jsonc: jsonConfig },
    filenames: { 'tsconfig.json': jsonConfig, 'jsconfig.json': jsonConfig, '.eslintrc': jsonConfig, '.babelrc': jsonConfig },
    markers: ['package.json'],
    command: ['vscode-json-language-server', stdio],
    initializationOptions: { handledSchemaProtocols: ['file'] },
    settings: { json: { validate: { enable: true } } }
  },
  [yaml]: {
    languages: { yml: 'yaml', yaml: 'yaml' },
    filenames: { '.clangd': 'yaml', '.clang-format': 'yaml', '.clang-tidy': 'yaml' },
    markers: ['.yamllint'],
    command: [yaml, stdio],
    settings: { yaml: { schemaStore: { enable: false } }, redhat: { telemetry: { enabled: false } } },
    diagnostics: 'push'
  },
  lemminx: {
    languages: { xml: 'xml', xsd: 'xml', xsl: 'xml', xslt: 'xml' },
    markers: ['pom.xml', 'build.xml'],
    command: ['lemminx'],
    settings: { xml: { downloadExternalResources: { enabled: false }, validation: { resolveExternalEntities: false } } },
    diagnostics: 'push'
  },
  [bash]: {
    documentFallback: true,
    languages: { bash: 'shellscript', sh: 'shellscript' },
    filenames: { '.bashrc': 'shellscript', '.bash_profile': 'shellscript', '.bash_aliases': 'shellscript' },
    markers: ['.shellcheckrc'],
    command: [bash, 'start'],
    readyDocument: 'symbol',
    settings: { bashIde: { shellcheckPath: '' } },
    diagnostics: 'push'
  },
  sqls: {
    languages: { sql: 'sql', mysql: 'sql' },
    markers: [],
    command: ['sqls'],
    env: { XDG_CONFIG_HOME: cache },
    diagnostics: 'none'
  },
  [lua]: {
    languages: { lua: 'lua' },
    markers: ['.luarc.json', '.luarc.jsonc', '.luacheckrc', '.stylua.toml', 'stylua.toml', 'selene.toml'],
    command: [lua],
    readyDocument: 'symbol',
    initializationOptions: { workspaceTrusted: false },
    settings: { Lua: { workspace: { checkThirdParty: false } } },
    diagnostics: 'push'
  }
}

export const languages: ServerConfig[] = Object.entries(registry).map(([id, server]) => ({ id, package: id, ...server }))
