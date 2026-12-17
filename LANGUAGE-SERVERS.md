# 语言服务与实测依据

[语言配置](crates/il/languages.json) 决定文件、根目录、启动参数与初始化选项。[安装目录表](crates/il-installer/src/catalog.json) 决定包、版本、平台与来源。两者通过 `package` 关联。普通用户只需在项目内查询。表里的服务 ID 可用于 `--server`。

## 默认引擎与来源

下表记录 2026-12-17 的内置选择。实际版本以 `il servers` 和用户覆盖配置为准。服务按需单独安装，分别遵循上游许可证。平台栏说明分发形式，实测结论另列。macOS 目标为 Apple Silicon 和 Intel，Windows 目标为原生 x64。

| 语言与服务 ID | 上游与内置版本 | 许可 | 来源与运行要求 |
| --- | --- | --- | --- |
| Java · `jdtls` | [Eclipse JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls) 1.64.0 | EPL-2.0 | Eclipse 发行包，JDK 25+ 和 [Lombok](https://projectlombok.org/)（MIT） |
| Kotlin · `kotlin-analyzer` | [kotlin-analyzer](https://github.com/bash-spbu/kotlin-analyzer) 1.3.0 | Apache-2.0 | 按架构选原生包，构建模型使用项目 JDK |
| Vue · `vue-language-server` | [Vue Language Tools](https://github.com/vuejs/language-tools) 3.4.1 | MIT | npm 包 `@vue/language-server` 与同版本 `@vue/typescript-plugin`，配合下行服务 |
| TypeScript、JavaScript · `typescript-language-server` | [TypeScript Language Server](https://github.com/typescript-language-server/typescript-language-server) 6.1.0 | [Apache-2.0，含 MIT 代码](https://github.com/typescript-language-server/typescript-language-server/blob/master/LICENSE) | npm，搭配 [TypeScript](https://github.com/microsoft/TypeScript) 6.0.3（Apache-2.0） |
| Python · `pyright` | [Pyright](https://github.com/microsoft/pyright) 1.1.414 | MIT | npm 的 `pyright-langserver`，项目解释器和库影响导入解析 |
| Go · `gopls` | [Go 官方语言服务](https://go.dev/gopls/) v0.25.0 | BSD-3-Clause | Go 模块 `golang.org/x/tools/gopls`，使用 Go 工具链 |
| Rust · `rust-analyzer` | [rust-analyzer](https://github.com/rust-lang/rust-analyzer) 2026-12-14 | MIT 或 Apache-2.0 | GitHub Release，需 Cargo、rustc、标准库和源码 |
| C、C++ · `clangd` | [clangd](https://github.com/clangd/clangd) 23.1.0 | [Apache-2.0 WITH LLVM-exception](https://github.com/llvm/llvm-project/blob/main/clang/LICENSE.TXT) | GitHub Release，macOS 通用包或 Windows x64 ZIP |
| C# · `csharp-language-server` | [csharp-ls](https://github.com/razzmatazz/csharp-language-server) 0.28.0 | MIT | NuGet 工具 `csharp-ls`，.NET 10 SDK |
| HTML · `html-lsp` | [HTML Language Service](https://github.com/microsoft/vscode-html-languageservice) | MIT | npm 的 [vscode-langservers-extracted](https://github.com/hrsh7th/vscode-langservers-extracted) 4.10.0 |
| CSS、SCSS、Less · `css-lsp` | [CSS Language Service](https://github.com/microsoft/vscode-css-languageservice) | MIT | 与 HTML 共用同版本 npm 包，独立入口和进程 |
| JSON、JSONC · `json-lsp` | [JSON Language Service](https://github.com/microsoft/vscode-json-languageservice) | MIT | 与 HTML 共用同版本 npm 包，独立入口和进程 |
| YAML · `yaml-language-server` | [Red Hat YAML](https://github.com/redhat-developer/yaml-language-server) 2.0.0 | MIT | npm，关闭 SchemaStore 自动下载和 Red Hat 遥测 |
| XML · `lemminx` | [Eclipse LemMinX](https://github.com/eclipse-lemminx/lemminx) | EPL-2.0 | [Red Hat XML 0.31.0 原生包](https://github.com/redhat-developer/vscode-xml/releases/tag/0.31.0)，按架构选择 |
| Bash · `bash-language-server` | [Bash Language Server](https://github.com/bash-lsp/bash-language-server) 5.8.1 | MIT | npm 的 `bash-language-server start`，禁用额外 ShellCheck 进程 |
| SQL · `sqls` | [sqls](https://github.com/sqls-server/sqls) v0.2.48 | MIT | Apple Silicon 从 Go 模块构建，需 Xcode 命令行工具。Intel Mac 和 Windows 取官方 x64 二进制，查别名无需数据库 |
| Lua · `lua-language-server` | [LuaLS](https://github.com/LuaLS/lua-language-server) 3.19.4 | MIT | GitHub Release，原生包自带运行环境 |

Windows ARM64 目前按系统的 x64 仿真能力运行。部分上游（如 rust-analyzer）提供原生 ARM64 包，clangd、LuaLS、LemMinX 等本轮采用的 Windows 包仅取 x64。Windows ARM64 原生全链路尚未验证。可选的 IntelliJ Server 沿用单独的许可和启用流程，默认不参与安装或发现。

### 版本与能力边界

- [Vue 官方说明](https://github.com/vuejs/language-tools/tree/master/packages/language-server) 指定了 `tsserver/request` 和 `tsserver/response` 协作协议。Vue 和 TypeScript 使用相同的项目标识文件，TypeScript 6 保留当前插件所需的 `tsserver.js`。
- [Rust 的配置](https://rust-analyzer.github.io/book/configuration.html) 默认只查类型。il 启用全符号查询并等待 [cachePriming 结束](https://github.com/rust-lang/rust-analyzer/blob/2026-12-14/crates/rust-analyzer/src/main_loop.rs)。默认关闭构建脚本、过程宏与保存时运行 Cargo 检查。生成代码、宏和编译器诊断的覆盖因此受限。
- [clangd 的索引](https://clangd.llvm.org/design/indexing) 依赖编译数据库。缺少 `compile_commands.json` 或正确的头文件搜索路径时，单文件查询成功也无法保证跨翻译单元引用完整。
- Mason 中 csharp-ls 0.24.0 的 [outgoingCalls](https://github.com/razzmatazz/csharp-language-server/blob/0.24.0/src/CSharpLanguageServer/Handlers/CallHierarchy.fs) 直接返回空值。[上游变更记录](https://github.com/razzmatazz/csharp-language-server/blob/main/CHANGELOG.md) 显示 0.27.0 起才有实际实现，0.29.0 起要求 .NET 11 并引入自动还原。内置版本选择 0.28.0。
- 三个 VS Code 语言服务的底层库仍在维护，独立提取包 [4.10.0](https://www.npmjs.com/package/vscode-langservers-extracted/v/4.10.0) 维护频率较低。功能按该包实际提供的版本判断。
- [sqls 的定义实现](https://github.com/sqls-server/sqls/blob/v0.2.48/internal/handler/definition.go) 仅解析当前文档中的 SQL 别名。il 将 sqls 的配置目录指向工作区缓存，默认不读取用户常规配置目录中的数据库连接。

## 复用与许可

| 方式 | 上游 | 使用范围 |
| --- | --- | --- |
| 直接依赖 | [lsp-types](https://github.com/gluon-lang/lsp-types) · MIT，[lsp-server](https://github.com/rust-lang/rust-analyzer/tree/master/lib/lsp-server) · MIT / Apache-2.0 | Rust 协议类型、方法常量和 JSON-RPC 消息模型 |
| 直接依赖 | [Tree-sitter](https://github.com/tree-sitter/tree-sitter) 及 Java、Kotlin SG、HTML、CSS 语法库 | 解析本地声明、字段、源码范围和语义调用点的位置。引用和调用边只使用服务器的结果 |
| 直接依赖 | [Oxc](https://github.com/oxc-project/oxc) 与 [Oxc Resolver](https://github.com/oxc-project/oxc-resolver) · MIT | 解析 TypeScript、JavaScript 和 Vue 脚本的声明，按 tsconfig 与包清单绑定模块的导入导出 |
| 迁移参考 | [vscode-languageserver-node](https://github.com/microsoft/vscode-languageserver-node) · MIT | 旧客户端的协议协商和消息行为 |
| 协议依据 | [Microsoft LSP](https://github.com/microsoft/language-server-protocol) · 规范 CC BY 4.0，代码 MIT | 能力协商、文档同步、调用层级与诊断 |
| 安装元数据 | [Mason Registry](https://github.com/mason-org/mason-registry/tree/b341fd449fd06c717738d59298efc33f798ecff3/packages) · Apache-2.0 | 筛选 `package.yaml` 中的包标识、来源、版本、依赖、平台资产和命令，另行核对发行包与校验值 |
| 配置依据 | [nvim-lspconfig](https://github.com/neovim/nvim-lspconfig/tree/6658acf2ccc5234cc779207df69e0c82abb6b5f4/lsp) · Apache-2.0 | 启动参数、语言标识、根目录标记和初始化项，按无编辑器场景调整 |
| 架构参考 | [mason.nvim](https://github.com/mason-org/mason.nvim) · Apache-2.0，[Helix](https://github.com/helix-editor/helix/blob/master/languages.toml) · MPL-2.0 | 分来源安装、安装目录、语言和多服务配置 |
| 架构参考 | [agent-lsp](https://github.com/blackwell-systems/agent-lsp) · MIT，[serena-cli](https://github.com/Be90nia/serena-cli) · MIT | 能力映射、会话管理和索引就绪信号 |
| 行为参考 | [lsp-client](https://github.com/johannilsson/lsp-client/tree/089fcaa36015d471b9a742baf59cf304693f29fc) | 查阅进度等待与调用层级行为，该提交未找到明确许可证，未复制其代码 |

已有源码改编见 [NOTICE](NOTICE)。上游 GitHub 仓库、包清单、发行包与许可按本次选型时的状态记录。il 无需启动这些编辑器或执行远端注册表中的脚本。

## 原生程序的实测

- [Java、Kotlin 和进程交接](VALIDATION.md)
- [Vue、TypeScript、JavaScript 和 Python](WEB.md)
- [Go、Rust、C、C++、C#、标记语言、Bash、SQL 和 Lua](RUST-SERVERS.md)
