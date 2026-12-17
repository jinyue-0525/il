import { existsSync, realpathSync } from 'node:fs'
import { delimiter, dirname, isAbsolute, join } from 'node:path'
import { executable, windows } from '../../../core/platform.js'
import { download, extract, run, stage, store, withLock } from './storage.js'

export const Runtime = { go: 'go', rust: 'rust', dotnet: 'dotnet', npm: 'npm' } as const
export type Runtime = typeof Runtime[keyof typeof Runtime]
const versions = { go: '1.27.5', rust: '1.100.1', dotnet: '10.0.405', npm: '11.11.0' }
export const target = windows ? 'win' : process.arch === 'arm64' ? 'arm64' : 'x64'
export const rustTarget = windows ? 'x86_64-pc-windows-msvc' : (process.arch === 'arm64' ? 'aarch64' : 'x86_64') + '-apple-darwin'
const extension = windows ? '.zip' : '.tar.gz'
const goTarget = windows ? 'windows-amd64' : 'darwin-' + (process.arch === 'arm64' ? 'arm64' : 'amd64')
const dotnetTarget = windows ? 'win-x64' : 'osx-' + process.arch
const rustExtension = windows ? '.tar.gz' : '.tar.xz'
const npmCli = 'bin/npm-cli.js'
const bundledNpm = join(dirname(process.execPath), windows ? '' : '../lib', 'node_modules/npm', npmCli)
const checksums = {
  npm: 'f36811c4aae1fde639527368ae44c571d050006a608d67a191f195a801a52637a312d259186254aa3a3799b05335b7390539cf28656d18f0591a1125ba35f973',
  go: {
    arm64: 'fc3e42ad253316ca380b8c79650e5949a2070035240bcba14020400eef19d2b0',
    x64: '830cfc7aa9cac957f03908131bee2a0e0e5d5b22f1596e2b5dcdd8740e1ee597',
    win: 'd32fac0b088b92c35df5c230fd5e8a71f3b68c5196c5c53dd349cbcb989e1847'
  },
  dotnet: {
    arm64: '4930fde3d05c805ea811953d18fdad639dc5b06d865a24a5cbfa19552ec136b5cd30795d73c9cac5df4ec7e3f8c9236df154d2edb3ee3adbee0156f674cf4543',
    x64: '7bfabbb3225bf94932bbc22e2bd736b4198c4411845de25e0f20c890acc018d3748932e243110a378d328e4fef46869e484d74078b180fbf596f5ded22db77e5',
    win: '0f6f74b00a3a610520f722ae54ef00fdd5039df797eae23f42ed705a0d7d156759ca4aedbf888f5039d60d75e9a547e330e03e3f73a567a06c519fb09237c282'
  }
}
const rustArchives = {
  rustc: {
    arm64: '48a4996564c1abca4cc127fb6c4a074fa3f30a5a4e28541352410507dd994201',
    x64: '443b5a764d1d9ab3ccd3b21d21a9fb24068efa5165eb6e202c6b53277b50db7b',
    win: 'a7b9a26622f73a766420dfda1537b9db46e8bb824f61cad5723e2084353bfc20'
  }[target],
  cargo: {
    arm64: 'cac3f5071773bce283547d7077c6503762d416f30eaf6cfdb0fca7664bd1887f',
    x64: 'fdca44fb047b4a105cdf507c5698fa880990d7130edeb7ba21dcf017c4c560ba',
    win: '3c798b63cca76130374776b2d766aa54a12ce76f869b426e0e8eea333babf07c'
  }[target],
  'rust-std': {
    arm64: '8095a1b29a4ea8cc9233515a47aacc7708c2ff79a5b9b914242ce4dff1627b84',
    x64: 'c3e882195d02fc6af0444a67e2929431f041d867ca1018a853acb61052108c4c',
    win: '9c84d2c6d08edc061bb86653995dc371d15a2a698b6f7c2b2f05f8e4bc591dbb'
  }[target],
  'rust-src': windows ? '6371047fbdd595fa0df700f45b829d2c26e69b35e8556f8fe43b0c5ac6656e92'
    : '7fa2b6310c255785f6567c5745b38a7c75070703f777d0c8c53a867019b31128'
}
const runtimeDirectory = join(store, 'runtime')
const sha512 = 'sha512'
const rustSource = 'rust-src'
const rustStrip = 2
const requiredGo = /go1\.(2[7-9]|[3-9]\d)\./
const requiredDotnet = /^10\./m

function local(name: string) {
  return process.env.PATH?.split(delimiter).filter(isAbsolute).map(dir => join(dir, executable(name))).find(existsSync)
}

export async function ensureRuntime(runtime: Runtime) {
  const root = join(runtimeDirectory, runtime)
  const home = join(root, versions[runtime])
  const options = { cwd: store, windowsHide: true }
  switch (runtime) {
    case Runtime.npm:
      if (existsSync(bundledNpm)) return bundledNpm
      break
    case Runtime.go: {
      const go = local(runtime)
      if (go && requiredGo.test((await run(go, ['version'], options)).stdout)) return go
      break
    }
    case Runtime.rust: {
      const rustc = local('rustc')
      if (rustc && local('cargo')) {
        const { stdout } = await run(rustc, ['--print', 'sysroot'], options)
        if (existsSync(join(stdout.trim(), 'lib/rustlib/src/rust/library'))) return rustc
      }
      break
    }
    case Runtime.dotnet: {
      const dotnet = local(runtime)
      if (dotnet && requiredDotnet.test((await run(dotnet, ['--list-sdks'], options)).stdout)) return realpathSync(dotnet)
      break
    }
  }
  await withLock(root, () => stage(home, async dir => {
    const file = join(dir, 'runtime' + extension)
    const version = versions[runtime]
    switch (runtime) {
      case Runtime.npm:
        await download('https://registry.npmjs.org/npm/-/npm-' + version + '.tgz', file, checksums.npm, sha512)
        await extract(file, dir, 1)
        break
      case Runtime.go:
        await download('https://go.dev/dl/go' + version + '.' + goTarget + extension, file, checksums.go[target])
        await extract(file, dir, 1)
        break
      case Runtime.dotnet:
        await download('https://builds.dotnet.microsoft.com/dotnet/Sdk/' + version + '/dotnet-sdk-' +
          version + '-' + dotnetTarget + extension, file, checksums.dotnet[target], sha512)
        await extract(file, dir)
        break
      case Runtime.rust:
        for (const [component, hash] of Object.entries(rustArchives)) {
          const suffix = component === rustSource ? '' : '-' + rustTarget
          const url = 'https://static.rust-lang.org/dist/2026-11-27/' + component + '-' + version + suffix + rustExtension
          await download(url, file, hash)
          await extract(file, dir, rustStrip)
        }
    }
  }))
  switch (runtime) {
    case Runtime.npm: return join(home, npmCli)
    case Runtime.go: return join(home, 'bin', executable(runtime))
    case Runtime.dotnet: return join(home, executable(runtime))
    case Runtime.rust: return join(home, 'bin', executable('rustc'))
  }
}
