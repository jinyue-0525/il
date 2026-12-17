import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { rename, rm, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { gunzipSync } from 'node:zlib'
import { macOS, windows } from '../../../core/platform.js'
import { messages } from '../../../messages.js'
import { download, extract, run, stage, withLock } from '../packages/storage.js'
import { runtimeJdk } from './build.js'
import { Binaries, Engines, IdeaHashLength, Releases, jdtHome, managedJdk } from './jvm-config.js'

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


export async function installIdea(flag?: string, accepted?: string) {
  const arch = buildTarget()
  const { idea, receipt, agreement } = Binaries
  if (!existsSync(idea)) {
    const dir = dirname(receipt)
    const extension = windows ? '.win.zip' : '.sit'
    const archive = join(dir, 'server' + extension)
    const suffix = arch === 'arm64' ? '-aarch64' : ''
    const url = 'https://download.jetbrains.com/language-server/intellij-server/' + Releases.idea
    mkdirSync(dir, { recursive: true })
    await download(url + '/intellij-server-' + Releases.idea + suffix + extension, archive, checksums.idea[arch])
    if (windows) await extract(archive, dir)
    else {
      await run('ditto', ['-x', '-k', archive, dir])
      await rm(archive)
    }
  }
  const hash = createHash('sha256').update(readFileSync(agreement)).digest('hex').slice(0, IdeaHashLength)
  if (flag === '--accept-eula') {
    if (accepted !== hash) throw new Error(messages.eulaMismatch)
    writeFileSync(receipt, hash + '\n')
  } else console.log(messages.eula(agreement, hash))
  console.log(messages.license(idea))
}


const temurinLock = managedJdk + '-install'
const runtimeReady = () => existsSync(join(runtimeJdk(), Binaries.java))
const java = { version: Releases.jdt, path: jdtHome, command: Binaries.jdt }
const kotlin = { version: Releases.kotlin, path: dirname(Binaries.kotlin), command: Binaries.kotlin }
export const jvmPackage = (id: string) => id === Engines.java ? java : id === Engines.kotlin ? kotlin : undefined
export const installed = (pkg: typeof java | typeof kotlin) => runtimeReady() && existsSync(pkg.command) &&
  (pkg !== java || existsSync(Binaries.lombok))

export async function provision(pkg: typeof java | typeof kotlin) {
  const arch = buildTarget()
  if (!runtimeReady()) await withLock(temurinLock, () => stage(managedJdk, async dir => {
    const cpu = arch === 'arm64' ? 'aarch64' : 'x64'
    const { temurin, temurinBuild } = Releases
    const url = 'https://github.com/adoptium/temurin25-binaries/releases/download/jdk-' + temurin + '%2B' + temurinBuild
    const os = windows ? 'windows' : 'mac'
    const extension = windows ? '.zip' : '.tar.gz'
    const archive = join(dir, 'jdk' + extension)
    await download(url + '/OpenJDK25U-jdk_' + cpu + '_' + os + '_hotspot_' + temurin + '_' + temurinBuild + extension,
      archive, checksums.temurin[arch])
    await extract(archive, dir, 1)
  }))
  return withLock(pkg.path + '-install', async () => {
    if (pkg === java && !existsSync(Binaries.lombok)) {
      const url = 'https://repo.maven.apache.org/maven2/org/projectlombok/lombok/' + Releases.lombok
      const partial = Binaries.lombok + '.part'
      await download(url + '/lombok-' + Releases.lombok + '.jar', partial, checksums.lombok)
      await rename(partial, Binaries.lombok)
    }
    await stage(pkg.path, async dir => {
      if (pkg === java) {
        const archive = join(dir, 'jdtls.tar.gz')
        const url = 'https://download.eclipse.org/jdtls/milestones/' + Releases.jdt
        await download(url + '/jdt-language-server-' + Releases.jdt + '-' + Releases.jdtBuild + '.tar.gz', archive, checksums.jdt)
        await extract(archive, dir)
      } else {
        const target = windows ? 'x86_64-pc-windows-msvc' : (arch === 'arm64' ? 'aarch64' : 'x86_64') + '-apple-darwin'
        const archive = join(dir, 'analyzer.gz')
        const url = 'https://github.com/bash-spbu/kotlin-analyzer/releases/download/v' + Releases.kotlin
        await download(url + '/kotlin-analyzer-' + target + '.gz', archive, checksums.kotlin[arch])
        await writeFile(join(dir, windows ? Engines.kotlin + '.exe' : Engines.kotlin), gunzipSync(readFileSync(archive)), { mode: 0o755 })
        await rm(archive)
      }
    })
  })
}
