import { Transport } from '../protocol.js'
import { Origin } from '../contracts.js'
import { messages } from '../../../messages.js'
import { tar, windows } from '../../../core/platform.js'
import * as LSP from 'vscode-languageserver-protocol/node'
// Adapted from intellij-lsp.nvim launch, progress and decompiler, and ij-lsp-sbx-kit daemon.js. See NOTICE.
import { createHash } from 'node:crypto'
import { spawnSync } from 'node:child_process'
import { existsSync, readFileSync, realpathSync } from 'node:fs'
import { Engines, Languages, ProjectMarkers, Binaries, IdeaHashLength, Idea, Importer, Schemes } from './jvm-config.js'
import { join } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { projectRoot, jdk, hasGradle } from './build.js'
import type { LanguageServerProvider, ServerConfig, Source } from '../provider.js'
import { jvmAdapter } from './jvm.js'

const { idea: launcher, receipt, agreement, router } = Binaries
export const jvm: ServerConfig = {
  id: Engines.idea, languages: Languages,
  markers: ProjectMarkers, command: [launcher]
}
function sourceArchive(uri: string, root: string) {
  const runtime = Schemes.runtime + ':/'
  if (uri.startsWith(runtime)) return [join(jdk(root), 'lib/src.zip'), uri.slice(runtime.length)]
  const [file, entry] = uri.slice(Schemes.jar.length + 1).split('!/')
  if (!file?.startsWith(Transport.file) || !entry) return
  const jar = fileURLToPath(file)
  return [jar.slice(0, -'.jar'.length) + '-sources.jar', decodeURIComponent(entry)]
}

export const jetbrains: LanguageServerProvider = {
  root: projectRoot,
  schemes: [Schemes.jar, Schemes.runtime],
  availability() {
    if (!existsSync(launcher)) return messages.installIdea
    const hash = createHash('sha256').update(readFileSync(agreement)).digest('hex').slice(0, IdeaHashLength)
    if (!existsSync(receipt) || readFileSync(receipt, 'utf8').trim() !== hash) {
      return messages.noConsent
    }
    return undefined
  },
  launch(project) {
    const { root, cache } = project
    const sdk = realpathSync(jdk(root))
    const rootUri = pathToFileURL(root).href
    const system = ['--system-path', join(cache, 'server')]
    const args = existsSync(router)
      ? [router, '--server-launcher', launcher, '--workspace-id', root, ...system, '--', '--idle-timeout=15s']
      : [launcher, '--stdio', ...system]
    return {
      command: [...args, '--data-sharing=none', '--eula', readFileSync(receipt, 'utf8').trim()],
      env: { JAVA_HOME: sdk, INTELLIJ_LSP_PORT_DIR: cache, IJ_LAUNCHER_DEBUG: undefined },
      settings: { intellij: { trace: { server: 'off' }, dataSharing: 'none', jdkForSymbolResolution: sdk, projects: [] } },
      capabilities: { experimental: { licensingUi: true } },
      initializationOptions: {
        defaultSdk: sdk, defaultJdk: sdk, projects: [], indexDir: join(cache, 'index'),
        disableRocksDBWriteAheadLog: false, buildTools: { [rootUri]: hasGradle(root) ? Importer.gradle : Importer.maven }
      }
    }
  },
  serverPid({ root, cache }) {
    const hash = createHash('sha256').update(root).digest('hex').slice(0, IdeaHashLength)
    const path = join(cache, hash + '.port')
    return existsSync(path) ? Number(readFileSync(path, 'utf8').split('\n')[1]) : undefined
  },
  initialize(connection, fail) {
    return new Promise<void>(ready => {
      connection.onNotification(Idea.license, state => {
        if (state.featuresDeclined) fail(messages.noLicense)
      })
      connection.onNotification(Idea.state, state => {
        const bad = state.folders?.find((folder: { status: string }) => Idea.blocked.has(folder.status))
        if (bad || Idea.failed.has(state.phase)) {
          fail(messages.failedImport + ' ' + (bad?.message || state.message || state.phase))
        }
      })
      connection.onNotification(Idea.ready, () => ready())
    })
  },
  ...jvmAdapter,
  async readVirtual(uri, connection, capabilities, project) {
    if (!uri.startsWith('jar:') && !uri.startsWith('jrt:')) return
    if (!capabilities.executeCommandProvider) return
    const item = await connection.sendRequest<{ code: string, language: string } | null>(
      LSP.ExecuteCommandRequest.method, { command: Idea.decompile, arguments: [uri] })
    if (!item?.code) return
    const source: Source = { text: item.code, language: item.language, origin: Origin.decompiled }
    if (uri.endsWith('.java') || uri.endsWith('.kt') || uri.includes('-sources.jar!/')) source.origin = Origin.dependency
    else {
      const archive = sourceArchive(uri, project.root)
      if (archive && existsSync(archive[0])) {
        const [zip, entry] = archive
        const className = entry.split('$')[0].replace(/\.class$/, '')
        const path = className + (item.language === Languages.java ? '.java' : '.kt')
        const raw = windows
          ? spawnSync(tar, ['-xOf', zip, path], { encoding: 'utf8', windowsHide: true })
          : spawnSync('/usr/bin/unzip', ['-p', zip, path], { encoding: 'utf8' })
        if (raw.status === 0 && raw.stdout.trim() === item.code.trim()) source.origin = Origin.dependency
      }
    }
    return source
  }
}
