import { executable, windows } from '../../../core/platform.js'
import { Runtime, rustTarget, target } from './runtimes.js'
import { messages } from './messages.js'

export const Origin = { npm: 'npm', github: 'github', go: 'golang', nuget: 'nuget' } as const

interface Asset {
  file: string
  bin: string
  sha256: string
}

export type PackageSpec = {
  id: string
  name: string
  version: string
  bin: string
  extras?: string[]
  runtime?: Runtime
  pinned?: boolean
} & (
  | { origin: typeof Origin.github, asset: Asset }
  | { origin: typeof Origin.go, asset?: Asset }
  | { origin: typeof Origin.npm | typeof Origin.nuget, asset?: never }
)

export const platform = windows ? 'win_x64' : 'darwin_' + process.arch
export const vuePlugin = '@vue/typescript-plugin'
export const vscode = 'vscode-langservers-extracted'
export const versionToken = '{{version}}'
const ts = 'typescript@6.0.3'
const rustFile = 'rust-analyzer-' + rustTarget
const xmlFile = windows ? 'lemminx-win32' : process.arch === 'arm64' ? 'lemminx-osx-aarch_64' : 'lemminx-osx-x86_64'
const luaFile = 'lua-language-server-' + versionToken + '-'
const sqls = 'sqls'

function npm(id: string, version: string, options?: { name?: string, bin?: string, extras?: string[] }): PackageSpec {
  return { origin: Origin.npm, id, version, name: id, bin: id, ...options }
}

// Mason Registry 2026-12-17-bitter-jackal，保留受支持平台，校验值来自各上游 GitHub Release。
export const catalog: PackageSpec[] = [
  npm('typescript-language-server', '6.1.0', { extras: [ts] }),
  npm('vue-language-server', '3.4.1', { name: '@vue/language-server', extras: [ts, vuePlugin] }),
  npm('pyright', '1.1.414', { bin: 'pyright-langserver' }),
  npm('yaml-language-server', '2.0.0'),
  npm('bash-language-server', '5.8.1'),
  ...['html', 'css', 'json'].map(id => npm(id + '-lsp', '4.10.0', { name: vscode, bin: 'vscode-' + id + '-language-server' })),
  { origin: Origin.go, id: 'gopls', version: 'v0.25.0', name: 'golang.org/x/tools/gopls', bin: 'gopls', runtime: Runtime.go },
  {
    origin: Origin.go, id: sqls, version: 'v0.2.48', name: 'github.com/sqls-server/sqls', bin: sqls,
    // 上游仅发布 x64 二进制。Apple Silicon 通过 Go 构建本机版本，Windows 无需 CGo 工具链。
    runtime: target === 'arm64' ? Runtime.go : undefined,
    asset: target === 'arm64' ? undefined : {
      file: 'sqls-' + (windows ? 'windows' : 'darwin') + '-' + versionToken + '.zip',
      bin: executable(sqls),
      sha256: windows ? 'df6453b2ddcb4e748547d0288b826251a24af099749dc7a9ddea587aac3d4365'
        : 'b44165ca597a4b4298d56657bc911aa3ca8a591befefde4e29566923c6229f3d'
    }
  },
  {
    origin: Origin.nuget, id: 'csharp-language-server', version: '0.28.0', name: 'csharp-ls', bin: 'csharp-ls',
    // 0.27 开始提供真实 outgoingCalls，0.29 起要求 .NET 11。
    runtime: Runtime.dotnet, pinned: true
  },
  {
    origin: Origin.github, id: 'rust-analyzer', version: '2026-12-14', name: 'rust-lang/rust-analyzer', bin: 'rust-analyzer',
    runtime: Runtime.rust,
    asset: {
      file: rustFile + (windows ? '.zip' : '.gz'),
      bin: windows ? 'rust-analyzer.exe' : rustFile,
      sha256: {
        arm64: 'ee92f8dc78d46b0e8929d18da8184f40f6e839c009a7bc1b64a3d4ad00ee9e4f',
        x64: '558f50537c3852ca9f911c08fbc9252def05aedfa45f9c0ad641e93b4eab04db',
        win: '257bd90f70144fd737bd05bce8a465e4935b1dbf9765bfbc451147de65f6e7e5'
      }[target]
    }
  },
  {
    origin: Origin.github, id: 'clangd', version: '23.1.0', name: 'clangd/clangd', bin: 'clangd',
    asset: {
      file: 'clangd-' + (windows ? 'windows' : 'mac') + '-' + versionToken + '.zip',
      bin: 'clangd_' + versionToken + '/bin/' + executable('clangd'),
      sha256: windows ? '23412a240756a162e7b98a282f36aa2a23a88db5ce16a0cbc4fef7253768c810'
        : '1082e6638223b785ca2daf0939f13afcd0bb95c84ee9a4bbaff4745365159253'
    }
  },
  {
    origin: Origin.github, id: 'lemminx', version: '0.31.0', name: 'redhat-developer/vscode-xml', bin: 'lemminx',
    asset: {
      file: xmlFile + '.zip', bin: executable(xmlFile),
      sha256: {
        arm64: '462293d3b3b847ba005a2b16297910e7d7c389280a6cf1bb6ca18df11eff07a6',
        x64: '6072e55c3cc63cd9f51cd06a1c42e1b81fd34292cb0ef41fa1998cb1e8685bf8',
        win: '9a97e21c7eac2362f01a18b3ca535561149f9cd92616d06863f533ee791ee244'
      }[target]
    }
  },
  {
    origin: Origin.github, id: 'lua-language-server', version: '3.19.4', name: 'LuaLS/lua-language-server', bin: 'lua-language-server',
    asset: {
      file: luaFile + (windows ? 'win32-x64.zip' : 'darwin-' + process.arch + '.tar.gz:libexec/'),
      bin: windows ? 'bin/lua-language-server.exe' : 'exec:libexec/bin/lua-language-server',
      sha256: {
        arm64: '989887857042ee424e0685f2c75cf0081e4e939a56ffcbac4b4a393988066993',
        x64: '3072a274b6b912a3b5c683d908f54d25be24b09df89a2f4eef39376766087bd4',
        win: '2e4c5e5bf7c0efc88af194c16e5defe2bda684ed9c26bdcdfeb8408ca889e95c'
      }[target]
    }
  }
]

export function getSpec(id: string) {
  const spec = catalog.find(item => item.id === id)
  if (!spec) throw new Error(messages.unknownPackage + ' ' + id)
  return spec
}
