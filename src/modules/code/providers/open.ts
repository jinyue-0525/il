import { Origin } from '../contracts.js'
import { messages } from '../../../messages.js'
import * as LSP from 'vscode-languageserver-protocol/node'
import { existsSync, globSync, symlinkSync } from 'node:fs'
import { windows } from '../../../core/platform.js'
import { Jdt, Kotlin, ProjectMarkers as markers, Engines, Languages, Binaries, jdtHome, Schemes } from './jvm-config.js'
import { Progress } from '../protocol.js'
import { basename, isAbsolute, join } from 'node:path'
import { pathToFileURL } from 'node:url'
import type { LanguageServerProvider, ServerConfig } from '../provider.js'
import { javaVersion, jdk, projectRoot, runtimeJdk } from './build.js'
import { javaCallSites, javaQuery, jvmAdapter } from './jvm.js'

export const defaults: ServerConfig[] = [
  { id: Engines.java, languages: { java: Languages.java }, markers, command: [Binaries.jdt] },
  { id: Engines.kotlin, languages: { kt: Languages.kt, kts: Languages.kt }, markers, command: [Binaries.kotlin] }
]

const automatic = 'automatic'
const vmArgs = ['-javaagent:' + Binaries.lombok, '-Djava.import.generatesMetadataFilesAtProjectRoot=false',
  '-Xms128m', '-Xmx2g']
const equinoxArgs = [
  '-Declipse.application=org.eclipse.jdt.ls.core.id1', '-Declipse.product=org.eclipse.jdt.ls.core.product',
  '-Dosgi.bundles.defaultStartLevel=4', '-Dosgi.checkConfiguration=true',
  '-Dosgi.sharedConfiguration.area=' + pathToFileURL(join(jdtHome, Jdt.configuration)).href,
  '-Dosgi.sharedConfiguration.area.readOnly=true', '-Dosgi.configuration.cascaded=true',
  '-Djdk.xml.maxGeneralEntitySizeLimit=0', '-Djdk.xml.totalEntitySizeLimit=0',
  '--add-modules=ALL-SYSTEM', '--add-opens=java.base/java.util=ALL-UNNAMED',
  '--add-opens=java.base/java.lang=ALL-UNNAMED'
]
const common = {
  root: projectRoot,
  ...jvmAdapter,
  availability({ server }) {
    if (isAbsolute(server.command[0]) && !existsSync(server.command[0])) {
      return messages.install(Object.values(server.languages).join('/'), server.id)
    }
    return undefined
  }
} satisfies Partial<LanguageServerProvider>

export const jdtls: LanguageServerProvider = {
  ...common,
  availability(project) {
    if (project.server.command[0] === Binaries.jdt && !existsSync(Binaries.lombok)) return messages.install(Languages.java, basename(Binaries.lombok))
    return common.availability(project)
  },
  diagnosticCoverage: messages.javaMixed,
  symbolQuery: javaQuery,
  callSites: javaCallSites,
  schemes: [Schemes.jdt],
  launch({ root, server, cache }) {
    const sdk = jdk(root)
    const version = javaVersion(sdk).split('.')[0]
    const runtime = runtimeJdk()
    const plugins = join(jdtHome, 'plugins')
    const launch = server.command[0] === Binaries.jdt
      ? [join(runtime, Binaries.java), ...equinoxArgs, ...vmArgs, '-jar',
          ...globSync(Jdt.launcher, { cwd: plugins }).map(name => join(plugins, name))]
      : [...server.command, ...vmArgs.slice(1).map(arg => '--jvm-arg=' + arg)]
    const settings = { java: Object.assign({
      autobuild: { enabled: false },
      symbols: { includeSourceMethodDeclarations: true },
      configuration: { runtimes: [{ name: 'JavaSE-' + version, path: sdk, default: true }], updateBuildConfiguration: automatic },
      import: { gradle: { java: { home: sdk } }, maven: { offline: { enabled: process.env.IL_MAVEN_OFFLINE === '1' } } },
      project: { importOnFirstTimeStartup: automatic },
      references: { includeDecompiledSources: false },
      contentProvider: { preferred: ['fernflower'] },
      maven: { downloadSources: false }
    }, server.settings?.java) }
    return {
      command: [...launch, '-configuration', join(cache, 'config'), '-data', join(cache, 'workspace')],
      env: { JAVA_HOME: runtime, ...server.env },
      settings,
      initializationOptions: {
        workspaceFolders: [pathToFileURL(root).href], extendedClientCapabilities: { classFileContentsSupport: true },
        settings, ...server.initializationOptions
      }
    }
  },
  initialize(connection, fail) {
    return new Promise<void>(ready => {
      connection.onNotification(Jdt.status, status => {
        if (status.type === Jdt.ready) ready()
        if (status.type === Jdt.error) fail(messages.javaImport + ' ' + status.message)
      })
      connection.onNotification(LSP.LogMessageNotification.method, message => {
        if (message.type === LSP.MessageType.Error && message.message.includes(Jdt.classpathFailure) &&
          !Jdt.generated.some(dir => message.message.replaceAll('\\', '/').includes(dir))) {
          fail(messages.javaClasspath)
        }
      })
    })
  },
  validate: (uri, connection) => connection.sendNotification(Jdt.validate, { textDocument: { uri } }),
  async readVirtual(uri, connection) {
    if (!uri.startsWith('jdt:')) return
    const text = await connection.sendRequest<string>(Jdt.contents, { uri })
    if (!text) return
    const decompiled = Jdt.decompiled.some(prefix => text.startsWith(prefix))
    return { text, language: Languages.java, origin: decompiled ? Origin.decompiled : Origin.dependency }
  }
}

export const analyzer: LanguageServerProvider = {
  ...common,
  reads: [Languages.java],
  schemes: [Schemes.kotlin],
  coverage: Kotlin.coverage,
  launch({ root, server, cache }) {
    // Windows Java launchers can replace non-ANSI characters in the wrapper JAR path with '?'.
    const workspaceRoot = windows && /[^\x00-\x7f]/.test(root) ? join(cache, 'project') : root
    if (workspaceRoot !== root && !existsSync(workspaceRoot)) symlinkSync(root, workspaceRoot, 'junction')
    return {
      workspaceRoot, command: server.command, env: { JAVA_HOME: jdk(root), ...server.env },
      initializationOptions: { agentSockets: false, ...server.initializationOptions }, settings: server.settings
    }
  },
  initialize(connection, fail) {
    return new Promise<void>(ready => {
      connection.onNotification(Progress.method, ({ token, value }) => {
        if (String(token).startsWith(Kotlin.ready) && value.kind === Progress.begin) ready()
      })
      connection.onNotification(LSP.ShowMessageNotification.method, ({ type, message }) => {
        if (type === LSP.MessageType.Error || type === LSP.MessageType.Warning && message.toLowerCase().includes(Kotlin.exportIssue)) {
          fail(messages.kotlinImport + ' ' + message.trim())
        }
      })
    })
  },
  async readVirtual(uri, connection, capabilities) {
    const content = capabilities.workspace?.textDocumentContent
    if (!content?.schemes.includes(uri.split(':')[0])) return
    const { text } = await connection.sendRequest<{ text: string }>(LSP.TextDocumentContentRequest.method, { uri })
    return {
      text, language: uri.endsWith('.java') ? Languages.java : Languages.kt,
      origin: text.startsWith(Kotlin.decompiled) ? Origin.decompiled : Origin.dependency
    }
  }
}
