import { messages } from '../../../messages.js'
import { dataDirectory, executable, windows } from '../../../core/platform.js'
import { join } from 'node:path'

export const Engines = { java: 'jdtls', kotlin: 'kotlin-analyzer', idea: 'jetbrains' } as const
export const Languages = { java: 'java', kt: 'kotlin' } as const
export const Schemes = { jdt: 'jdt', kotlin: 'kotlin-analyzer-library', jar: 'jar', runtime: 'jrt' } as const
export const GradleSettings = ['settings.gradle.kts', 'settings.gradle']
export const MavenPom = 'pom.xml'
export const ProjectMarkers = [MavenPom, ...GradleSettings]
export const BuildInputs = [...ProjectMarkers, 'build.gradle', 'build.gradle.kts', 'gradle.properties', 'libs.versions.toml']
export const InstallPath = dataDirectory
export const JavaHome = '/usr/libexec/java_home'
export const Importer = { maven: 'maven', gradle: 'gradle' } as const

export const Jdt = {
  configuration: windows ? 'config_win' : 'config_mac',
  launcher: 'org.eclipse.equinox.launcher_*.jar',
  generated: ['target/generated-sources/', 'target/generated-test-sources/'],
  status: 'language/status', ready: 'ServiceReady', error: 'Error',
  validate: 'java/validateDocument', contents: 'java/classFileContents',
  classpathFailure: "is not on its project's build path",
  decompiled: ['// Source code is decompiled', '// Compiled from']
} as const
export const Kotlin = {
  ready: 'kotlin-analyzer/ready/', exportIssue: 'export', decompiled: '// Decompiled by kotlin-analyzer',
  coverage: messages.coverage
} as const
export const Idea = {
  license: 'jetbrains/licensing/state', state: 'intellij/workspaceImportState',
  ready: 'intellij/ready-for-test', decompile: 'decompile', blocked: new Set<string>(['FAILED', 'BLOCKED']), failed: new Set<string>(['FAILED', 'CANCELLED'])
} as const

export const Releases = {
  temurin: '25.0.5.1',
  temurinBuild: '2',
  jdt: '1.64.0',
  jdtBuild: '202612071418',
  lombok: '1.18.44',
  kotlin: '1.3.0',
  idea: '271.2085.0'
} as const
export const jdtHome = join(InstallPath, 'jdtls-' + Releases.jdt)
export const managedJdk = join(InstallPath, 'temurin-' + Releases.temurin + '-' + Releases.temurinBuild)
export const jdtMinimum = 25
const kotlinHome = join(InstallPath, 'kotlin-analyzer-' + Releases.kotlin)
const ideaHome = join(InstallPath, Releases.idea)
const ideaBundle = windows ? ideaHome : join(ideaHome, 'intellij-server-2027.1')
export const Binaries = {
  javaHome: windows ? managedJdk : join(managedJdk, 'Contents/Home'),
  java: join('bin', executable('java')),
  jdt: join(jdtHome, windows ? 'bin/jdtls.bat' : 'bin/jdtls'),
  lombok: join(InstallPath, 'lombok-' + Releases.lombok + '.jar'),
  kotlin: join(kotlinHome, executable(Engines.kotlin)),
  idea: join(ideaBundle, 'bin', executable('intellij-server')),
  router: join(ideaBundle, 'bin', executable('lsp-router')),
  receipt: join(ideaHome, 'accepted-eula'),
  agreement: join(ideaBundle, 'EULA.txt')
} as const
export const IdeaHashLength = 16
