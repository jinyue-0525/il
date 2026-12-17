# 语言服务与实测依据

[语言配置](src/modules/code/languages.ts) 决定文件、根目录、启动参数与初始化选项。[安装目录表](src/modules/code/packages/catalog.ts) 决定包、版本、平台与来源。两者通过 `package` 关联。普通用户只需在项目内查询。表里的服务 ID 可用于 `--server`。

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
| SQL · `sqls` | [sqls](https://github.com/sqls-server/sqls) v0.2.48 | MIT | Go 模块 `github.com/sqls-server/sqls`，查询别名无需数据库 |
| Lua · `lua-language-server` | [LuaLS](https://github.com/LuaLS/lua-language-server) 3.19.4 | MIT | GitHub Release，原生包自带运行环境 |

Windows ARM64 需区分系统和 Node 的进程架构。部分上游（如 rust-analyzer）提供原生 ARM64 包，clangd、LuaLS、LemMinX 等本轮采用的 Windows 包仅取 x64。Windows ARM64 原生全链路尚未验证。可选的 IntelliJ Server 沿用单独的许可和启用流程，默认不参与安装或发现。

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
| 直接依赖 | [vscode-languageserver-node](https://github.com/microsoft/vscode-languageserver-node) · MIT | `vscode-languageserver-protocol` 的协议类型、请求常量和通信实现 |
| 协议依据 | [Microsoft LSP](https://github.com/microsoft/language-server-protocol) · 规范 CC BY 4.0，代码 MIT | 能力协商、文档同步、调用层级与诊断 |
| 安装元数据 | [Mason Registry](https://github.com/mason-org/mason-registry/tree/b341fd449fd06c717738d59298efc33f798ecff3/packages) · Apache-2.0 | 筛选 `package.yaml` 中的包标识、来源、版本、依赖、平台资产和命令，另行核对发行包与校验值 |
| 配置依据 | [nvim-lspconfig](https://github.com/neovim/nvim-lspconfig/tree/6658acf2ccc5234cc779207df69e0c82abb6b5f4/lsp) · Apache-2.0 | 启动参数、语言标识、根目录标记和初始化项，按无编辑器场景调整 |
| 架构参考 | [mason.nvim](https://github.com/mason-org/mason.nvim) · Apache-2.0，[Helix](https://github.com/helix-editor/helix/blob/master/languages.toml) · MPL-2.0 | 分来源安装、安装目录、语言和多服务配置 |
| 架构参考 | [agent-lsp](https://github.com/blackwell-systems/agent-lsp) · MIT，[serena-cli](https://github.com/Be90nia/serena-cli) · MIT | 能力映射、会话管理和索引就绪信号 |
| 行为参考 | [lsp-client](https://github.com/johannilsson/lsp-client/tree/089fcaa36015d471b9a742baf59cf304693f29fc) | 查阅进度等待与调用层级行为，该提交未找到明确许可证，未复制其代码 |

已有源码改编见 [NOTICE](NOTICE)。上游 GitHub 仓库、包清单、发行包与许可按本次选型时的状态记录。il 无需启动这些编辑器或执行远端注册表中的脚本。

## 公开项目逐项实测

2026-12-17 在 Apple Silicon Mac 上用 il CLI 实测。每行执行全部 8 个命令，表内的“已验”表示对应示例得到可核对的结果，“部分”表示确有可用结果但覆盖受限或该示例只有空集，“不支持”表示 CLI 报 `unsupported` 或诊断明确列为未检查，“未验”表示没有实际查询证据。Java、Kotlin、Vue、TypeScript、JavaScript 和 Windows 的验证见 [README](README.md)。

| 语言 | symbol | refs | impl | def | source | check | callers | callees |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Python | 已验 | 已验 | 不支持 | 已验 | 已验 | 已验 | 已验 | 已验 |
| Go | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 |
| Rust | 已验 | 已验 | 已验 | 已验 | 已验 | 部分 | 已验 | 已验 |
| C | 已验 | 已验 | 部分 | 已验 | 部分 | 已验 | 已验 | 已验 |
| C++ | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 |
| C# | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 |
| HTML | 部分 | 已验 | 不支持 | 已验 | 已验 | 部分 | 不支持 | 不支持 |
| CSS | 部分 | 部分 | 不支持 | 已验 | 部分 | 已验 | 不支持 | 不支持 |
| JSON | 部分 | 不支持 | 不支持 | 不支持 | 已验 | 已验 | 不支持 | 不支持 |
| YAML | 部分 | 不支持 | 不支持 | 已验 | 已验 | 已验 | 不支持 | 不支持 |
| XML | 部分 | 已验 | 不支持 | 已验 | 已验 | 已验 | 不支持 | 不支持 |
| Bash | 已验 | 部分 | 不支持 | 已验 | 已验 | 部分 | 不支持 | 不支持 |
| SQL | 不支持 | 不支持 | 不支持 | 部分 | 不支持 | 不支持 | 不支持 | 不支持 |
| Lua | 已验 | 已验 | 部分 | 已验 | 已验 | 已验 | 不支持 | 不支持 |

### 查询位置与实际结果

路径和位置可直接传给 il。变更检查使用临时检出的公开项目中未跟踪的原文件，或单独放入临时 Git 目录的上游样本，没有执行业务测试。多语言项目可通过 `--server` 限定范围。HTML、CSS、JSON、YAML 和 XML 使用服务器返回的文档大纲查符号，范围限于大纲中的项。

| 项目 | 查询与结果 | `check --changed` |
| --- | --- | --- |
| [Click](https://github.com/pallets/click/tree/656c391) | `src/click/termui.py:244:18` 跳到 `src/click/utils.py:235:5`。定位并读取 `echo`，41 处引用、13 个文件，调用者含 `prompt_func`，下游含 `flush`。Pyright 未提供实现查询 | 1 个文件，0 错误、0 警告 |
| [google/uuid](https://github.com/google/uuid/tree/2d3c2a9) | `MustParse` 在 `uuid.go:194:6`，195:16 跳到 95:6 的 `Parse`。源码范围为该函数，21 处引用、4 个文件。调用者含 `Scan`，下游含 `xtob`。57:27 的实现查询反向返回 `builtin.go:317:6` 的接口方法 | 1 个文件，0 错误、0 警告 |
| [rustc-hash](https://github.com/rust-lang/rustc-hash/tree/d4175ce) | `src/lib.rs:111:15` 跳到 97:8。可搜、可读 `add_to_hash`，7 处引用，调用者含 `write_u8`，104:9 的下游含 `hash_bytes`。102:8 查询 `Hasher` 实现，含本文件 102:17 | 1 个文件，0 错误、0 警告，另有条件编译提示 |
| [cJSON](https://github.com/DaveGamble/cJSON/tree/6d9f244) | `cJSON.c:1229:14` 跳到 1131:23 的 `cJSON_ParseWithOpts`。找到 1 处引用，调用者 `cJSON_Parse`，下游含 `strlen`。普通 C 函数的实现查询为 `empty`。服务器大纲范围从返回类型宏内部开始，源码首行缺前缀 | 1 个文件，0 错误、0 警告 |
| [TinyXML-2](https://github.com/leethomason/tinyxml2/tree/8224e42) | `tinyxml2.cpp:1115:20` 跳到 1078:16 的 `XMLNode::ParseDeep`。检索出 7 个同名方法，读取该方法，3 处引用，5 个派生实现。调用者含 `Parse` 和递归回环，下游含 `ClosingType` | 1 个文件，0 错误、1 个头文件警告 |
| [csharp-ls 官方 C# 样本](https://github.com/razzmatazz/csharp-language-server/tree/545a3e6/tests/CSharpLanguageServer.Tests/Fixtures/genericProject/Project) | `OutgoingCallsTest.cs:8:34` 跳到 19:16 的 `Helper`，可读源码、2 处引用。调用者为 `Orchestrator` 和 `LocalHelper`，5:17 向下返回 5 个调用点。`SemanticTokenTest.cs:5:16` 的实现为 `Person` 与 `Student` | 9 个文件，5 错误、5 警告，含补全示例中故意未完成的表达式 |
| [MDN 猜数字示例](https://github.com/mdn/learning-area/blob/21973263ba859ff3477919087b488157f9d618a6/javascript/introduction-to-js-1/first-splash/number-guessing-game.html) | `number-guessing-game.html:70:14` 跳到 92:16。大纲和源码可定位内联 JS 的 `setGameOver`，92:18 反查得到第 70、74 行两处调用 | 1 个文件，0 错误、0 警告。仅验证内嵌脚本样本 |
| [TinyXML-2 样式表](https://github.com/leethomason/tinyxml2/blob/8224e42/docs/doxygen.css) | `doxygen.css:392:31` 的变量跳到 5:1。5:4 反查包含另一个主题下同名变量的声明。可搜、可读 391:1 的 `body` 规则，变量自身缺少大纲范围 | 1 个文件，0 错误、0 警告 |
| [Bootstrap starter](https://github.com/twbs/examples/blob/c10264b/starter/package.json) | `symbol scripts` 和 `source package.json:11:5` 返回 11:3 的完整配置块。其余导航请求均报告不支持 | 1 个文件，0 错误、0 警告 |
| [Unity YAML](https://github.com/DaveGamble/cJSON/blob/6d9f244/tests/unity/examples/example_3/target_gcc_32.yml) | `target_gcc_32.yml:20:13` 的别名跳到锚点 6:37。可搜、可读 3:1 的 `compiler` 配置块 | 1 个文件，未使用锚点提示 1 条 |
| [LemMinX 自带 XSD](https://github.com/eclipse-lemminx/lemminx/blob/169d0c9/org.eclipse.lemminx/src/main/resources/schemas/catalog/catalog-1.1.xsd) | `catalog-1.1.xsd:21:33` 跳到 11:23。11:26 反查有第 21、25 行两处引用。可按标签名 `simpleType` 搜索并读取 11:3 的元素，无法按属性值 `pubIdChars` 搜索 | 1 个文件，0 错误、0 警告 |
| [nvm](https://github.com/nvm-sh/nvm/tree/2c3c814) | `nvm.sh:60:11` 跳到 21:1 的 `nvm_echo`。可搜、可读函数。返回 3 个文件 425 处引用，包含 `install.sh` 中独立同名函数的作用域，无法据此断言全部为同一函数 | 1 个文件，0 错误、0 警告，仅服务器内置诊断 |
| [sqls 查询](https://github.com/sqls-server/sqls/blob/920fde7/internal/handler/testdata/format/select_basic.input.sql) | `select_basic.input.sql:3:16` 跳到 2:41 的子查询别名 `other`。没有完整声明范围或其余导航能力 | 1 个文件未检查，错误和警告为 `null` |
| [rxi/json.lua](https://github.com/rxi/json.lua/tree/dbf4b2d) | `json.lua:260:15` 跳到 165:16 的 `next_char`。符号、源码和 10 处引用可读。调用点的实现查询返回定义本身，定义处查询去重后为空 | 1 个文件，0 错误、0 警告，有未使用局部变量提示 |

C# 在包含中文与空格的路径中重复验证了双向调用。通过 `ArtifactsPath` 将设计时输出移出项目。Rust 使用 `CARGO_RESOLVER_LOCKFILE_PATH` 和 `CARGO_TARGET_DIR` 指向工作区缓存，使用内置工具链在没有锁文件的样本中查询后未新增 `Cargo.lock` 或 `target`。各语言项目自身的构建配置、工具链和依赖仍需可信。

### macOS 性能采样

单位为秒，RSS 单位为 MiB。安装列来自单独调用安装器，多个包有并行下载和锁等待，运行时另计。首查从 CLI 启动计时，这些采样复用包缓存。就绪为 `il status` 报告的服务握手和配置的等待条件，不能统一解释为全量索引耗时。热查为相同 PID 重复该请求。RSS 为 `ps` 对语言服务进程的单次采样，未合计子进程。不同运行中有并行负载，仅供量级参考。

| 引擎或语言 | 安装 | 首查 | 就绪 | 热查 | RSS |
| --- | ---: | ---: | ---: | ---: | ---: |
| Python | 3.13 | 1.01 | 0.624 | 0.11 | 218 |
| Go | 46.75 | 0.82 | 0.127 | 0.09 | 357 |
| Rust | 4.21 | 4.98 | 4.621 | 0.08 | 355 |
| C | 20.86 | 0.30 | 0.101 | 0.09 | 70 |
| C++ | 与 C 共用 | 0.38 | 0.201 | 0.09 | 147 |
| C# | 4.73 | 2.87 | 0.535 | 0.08 | 215 |
| HTML | 8.76 | 0.30 | 0.205 | 0.07 | 56 |
| CSS | 10.53 | 0.18 | 0.089 | 0.07 | 69 |
| JSON | 9.53 | 0.15 | 0.078 | 0.07 | 52 |
| YAML | 6.65 | 0.45 | 0.266 | 0.12 | 83 |
| XML | 6.63 | 1.43 | 1.272 | 0.16 | 31 |
| Bash | 7.64 | 0.59 | 0.300 | 0.17 | 275 |
| SQL | 57.81 | 0.15 | 0.056 | 0.08 | 18 |
| Lua | 3.41 | 1.03 | 0.812 | 0.27 | 26 |

除 JSON 使用 `source`，上表各行均使用对应示例的 `def`。Go 1.27.5 首次安装 23.97 秒，Rust 1.100.1 工具链 33.87 秒，.NET SDK 10.0.405 为 19.63 秒。C# 0.28.0 的安装已复用 0.24.0 的部分 NuGet 缓存。TypeScript 和 Vue 安装器单独计时分别为 6.20 秒和 20.66 秒。

另一次在 Pyright 尚未安装时执行 Click 定义查询，自动安装、启动、查询共 4.61 秒。改用首个真实文件的诊断作为就绪条件后，冷启动直接查 `symbol echo_via_pager` 用时 1.24 秒，命中 `src/click/termui.py:367:5`，同 PID 重复查询用时 0.25 秒。原因见 [Pyright 的工作区符号查询](https://github.com/microsoft/pyright/blob/c952004/packages/pyright-internal/src/languageService/workspaceSymbolProvider.ts) 和 [异步枚举源码的流程](https://github.com/microsoft/pyright/blob/c952004/packages/pyright-internal/src/analyzer/service.ts)。
