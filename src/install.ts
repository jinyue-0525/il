import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { chmodSync, existsSync, lstatSync, mkdirSync, readFileSync, readlinkSync, renameSync, symlinkSync, unlinkSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve, sep } from 'node:path'
import { gunzipSync } from 'node:zlib'
import { executable, macOS, pathKey, tar, windows } from './core/platform.js'
import { updateUserPath } from './windows.js'
import { Method, method, entrypoint, localBin, releaseLauncher, skills, skillSource, versionFile, versionId } from './distribution.js'
import { runtimeJdk } from './modules/code/providers/build.js'
import { Binaries, IdeaHashLength, Releases, managedJdk } from './modules/code/providers/jvm-config.js'
import { messages } from './messages.js'

const checksums = {
  temurin: {
    win32: '849d380ab0a64d9098e7d3a2de28beb73841c3b255c8284f019ccd8748c5eb5b',
    arm64: '248353ea41be39d5d2c1c67c7ce0ae4d1668966aacd0c5308464bc1be42f677b',
    x64: 'b4b96fb7b9babd1b4faab1238e1835d0d7dd77b0690d220643c749a9ac00db36'
  },
  jdt: '3621cbc4649c676873676bfde8bcf07bf3ed08da19e04bd98ab8aff5debdf6fd',
  lombok: 'c6e91bfdc358bb1efb25ee185e95aaf9b600043e5f81d03bd76aefc01035bf86',
  kotlin: {
    win32: '24e1b8c6e3d72223f27d919f82954ffabda108906c442bf45636dd9b2c6e0c30',
    arm64: '18c09201db8f47b4b10e958b3413c9c6427de8f4cadb180d08ee85e1988c2e35',
    x64: '922f07ef0ade7350c72104493e863f640b451edfe957411ce3ac3bf184b7fd95'
  },
  idea: {
    win32: '9ab4ecd982a8abdfaa1fff1bcdd4246db2d071653168c78555a5869271ee3f9f',
    arm64: '0b8022627f20cdbe52508afbd5dcb3a6e18afc170fb84d8f70d92ad87b815a78',
    x64: '860e9ab04b99640790112a96de7f7df024b28bf3d6b573e5102a1a627b8e4a8e'
  }
}
function buildTarget() {
  const { arch } = process
  if (windows && arch === 'x64') return 'win32'
  if (macOS && (arch === 'arm64' || arch === 'x64')) return arch
  throw new Error(messages.unsupportedPlatform)
}

function download(url: string, file: string, checksum: string) {
  mkdirSync(dirname(file), { recursive: true })
  const partial = file + '.part'
  execFileSync(executable('curl'), ['-fsSL', '--proto', '=https', url, '-o', partial], { stdio: 'inherit' })
  const digest = createHash('sha256').update(readFileSync(partial)).digest('hex')
  if (digest !== checksum) throw new Error(messages.checksum + ' ' + url)
  renameSync(partial, file)
}

function link(source: string, target: string) {
  mkdirSync(dirname(target), { recursive: true })
  const existing = lstatSync(target, { throwIfNoEntry: false })
  if (existing) {
    const old = existing.isSymbolicLink() && resolve(dirname(target), readlinkSync(target))
    if (old && pathKey(old) === pathKey(source)) return
    const previous = existsSync(versionFile) && readFileSync(versionFile, 'utf8')
    if (!old || !previous || !pathKey(old).startsWith(pathKey(previous.slice(0, previous.lastIndexOf('@')) + sep))) {
      throw new Error(messages.occupied + ' ' + target)
    }
    unlinkSync(target)
  }
  symlinkSync(source, target, windows ? 'junction' : undefined)
}

export function installIdea(flag?: string, accepted?: string) {
  const arch = buildTarget()
  const { idea, receipt, agreement } = Binaries
  if (!existsSync(idea)) {
    const dir = dirname(receipt)
    const extension = windows ? '.win.zip' : '.sit'
    const archive = join(dir, 'server' + extension)
    const suffix = arch === 'arm64' ? '-aarch64' : ''
    const url = 'https://download.jetbrains.com/language-server/intellij-server/' + Releases.idea
    download(url + '/intellij-server-' + Releases.idea + suffix + extension, archive, checksums.idea[arch])
    if (windows) execFileSync(tar, ['-xf', archive, '-C', dir])
    else execFileSync('ditto', ['-x', '-k', archive, dir])
    unlinkSync(archive)
  }
  const hash = createHash('sha256').update(readFileSync(agreement)).digest('hex').slice(0, IdeaHashLength)
  if (flag === '--accept-eula') {
    if (accepted !== hash) throw new Error(messages.eulaMismatch)
    writeFileSync(receipt, hash + '\n')
  } else console.log(messages.eula(agreement, hash))
  console.log(messages.license(idea))
}

export function install() {
  const arch = buildTarget()
  if (runtimeJdk() === Binaries.javaHome && !existsSync(Binaries.javaHome)) {
    const cpu = arch === 'arm64' ? 'aarch64' : 'x64'
    const { temurin, temurinBuild } = Releases
    const url = 'https://github.com/adoptium/temurin25-binaries/releases/download/jdk-' + temurin + '%2B' + temurinBuild
    const os = windows ? 'windows' : 'mac'
    const extension = windows ? '.zip' : '.tar.gz'
    const archive = managedJdk + extension
    download(url + '/OpenJDK25U-jdk_' + cpu + '_' + os + '_hotspot_' + temurin + '_' + temurinBuild + extension,
      archive, checksums.temurin[arch])
    mkdirSync(managedJdk, { recursive: true })
    execFileSync(tar, ['-xf', archive, '--strip-components=1', '-C', managedJdk])
    unlinkSync(archive)
  }
  if (!existsSync(Binaries.jdt)) {
    const dir = dirname(dirname(Binaries.jdt))
    const archive = join(dir, 'jdtls.tar.gz')
    const url = 'https://download.eclipse.org/jdtls/milestones/' + Releases.jdt
    download(url + '/jdt-language-server-' + Releases.jdt + '-' + Releases.jdtBuild + '.tar.gz', archive, checksums.jdt)
    execFileSync(tar, ['-xf', archive, '-C', dir])
    unlinkSync(archive)
  }
  if (!existsSync(Binaries.lombok)) {
    const url = 'https://repo.maven.apache.org/maven2/org/projectlombok/lombok/' + Releases.lombok
    download(url + '/lombok-' + Releases.lombok + '.jar', Binaries.lombok, checksums.lombok)
  }
  if (!existsSync(Binaries.kotlin)) {
    const target = windows ? 'x86_64-pc-windows-msvc' : (arch === 'arm64' ? 'aarch64' : 'x86_64') + '-apple-darwin'
    const archive = Binaries.kotlin + '.gz'
    const url = 'https://github.com/bash-spbu/kotlin-analyzer/releases/download/v' + Releases.kotlin
    download(url + '/kotlin-analyzer-' + target + '.gz', archive, checksums.kotlin[arch])
    writeFileSync(Binaries.kotlin, gunzipSync(readFileSync(archive)))
    unlinkSync(archive)
    if (!windows) chmodSync(Binaries.kotlin, 0o755)
  }
  const channel = method()
  switch (channel) {
    case Method.source: link(entrypoint, localBin); break
    case Method.release: link(releaseLauncher, localBin); break
    case Method.brew:
    case Method.npm: break
  }
  for (const target of skills) link(skillSource, target)
  if (windows && (channel === Method.source || channel === Method.release)) updateUserPath(true)
  writeFileSync(versionFile, versionId)
}
