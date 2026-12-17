# Rust 版语言服务验证

2026-12-17 在 Apple Silicon Mac 上使用独立的用户目录和工作区配置。用户目录含空格，PATH 只有 `/usr/bin:/bin`。第三方语言服务及其工具链安装到用户目录。本文的测量范围为 macOS。Windows x64 的安装器通过了交叉编译检查，原生执行的结论以 Windows 运行记录为准。

## 安装与复用

使用 release 模式的 [il-installer](crates/il-installer/src/lib.rs) 直接调用安装接口，分两批并发下载。表内单位为秒，含网络下载、校验、解压、编译和等待共享安装锁的时间。两批共用缓存。首批检测到本机已安装的 JDK 25，第二批复用首批下载的 Node.js 24.24.0。未运行 JetBrains 的下载、授权或激活流程。

| 批次 | 服务 | 耗时 | 包与运行环境 |
| --- | --- | ---: | --- |
| 1 | Mason 注册表更新 | 4.24 | 校验并提取 15 个允许的条目 |
| 1 | kotlin-analyzer | 5.29 | 1.3.0 |
| 1 | LuaLS | 7.77 | 3.19.4 |
| 1 | JDT LS | 12.55 | 1.64.0 和 Lombok 1.18.44 |
| 1 | Pyright | 14.56 | 1.1.414，含私有 Node.js 和 npm |
| 1 | HTML、CSS、JSON | 30.57 | 三个并发请求共享一份 vscode-langservers-extracted 4.10.0 |
| 2 | TypeScript、JavaScript | 5.65 | typescript-language-server 6.1.0 和 TypeScript 6.0.3 |
| 2 | LemMinX | 6.37 | Red Hat XML 0.31.0 原生包 |
| 2 | Bash | 10.09 | bash-language-server 5.8.1 |
| 2 | YAML | 10.94 | yaml-language-server 2.0.0 |
| 2 | Vue | 17.89 | 语言服务和 TypeScript 插件 3.4.1，TypeScript 6.0.3 |
| 2 | clangd | 50.52 | 23.1.0 通用 Mac 包 |
| 2 | C# | 54.23 | csharp-ls 0.28.0，含 .NET SDK 10.0.405 |
| 2 | Rust | 56.85 | rust-analyzer 2026-12-14，含 rustc、Cargo、标准库和源码 1.100.1 |
| 2 | Go | 79.50 | gopls v0.25.0，与 sqls 共享 Go 1.27.5 |
| 2 | SQL | 95.24 | sqls v0.2.48，Apple Silicon 使用 Go 和本机 C 编译工具构建 |

单独卸载 HTML 后，CSS 仍能定位同一版本。在 npm 离线模式下再次启用 HTML 耗时 0.84 ms。另用原用户目录读取旧安装器的 JDT LS、Kotlin、TypeScript、Go、Rust 及其他服务记录，沿用原目录和版本。

[安装清单](crates/il-installer/src/catalog.json) 选取 [Mason Registry 2026-12-17-bitter-jackal](https://github.com/mason-org/mason-registry/releases/tag/2026-12-17-bitter-jackal) 中受支持平台的来源、依赖、版本和可执行文件。注册表更新时校验发布包摘要及已批准的来源和启动入口。不会执行远端注册表脚本。GitHub 安装包校验上游发行摘要，npm 安装禁用生命周期脚本。C# 固定在兼容 .NET 10 且已实现下游调用分析的 [0.28.0](https://github.com/razzmatazz/csharp-language-server/blob/0.28.0/CHANGELOG.md)。[sqls 官方发行包](https://github.com/sqls-server/sqls/releases/tag/v0.2.48) 的 Windows 与 Mac 二进制均为 x64，Apple Silicon 走 Go 模块安装。

## Rust CLI 命令实测

使用 `0.2.0-dev.0` 的 release 构建，Build ID 前缀 `57e3bd4a4129`，协议版本 2。每行均执行 8 条命令，指定 `--server` 并读取 `--json`。使用临时检出的上游源码，变更检查让原文件出现在 Git 的未跟踪清单，未改动文件内容。未运行各项目的测试。

“已验”表示样本得到可核对的结果。“部分”表示样本只覆盖部分场景、存在已知缺口或只返回空集。“不支持”表示服务或 CLI 实测报告不支持。表中未将初始化能力声明计为成功。

| 语言 | symbol | refs | impl | def | source | check --changed | callers | callees |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Go | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 |
| Rust | 已验 | 已验 | 已验 | 已验 | 已验 | 部分 | 已验 | 已验 |
| C | 已验 | 已验 | 部分 | 已验 | 部分 | 已验 | 已验 | 已验 |
| C++ | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 |
| C# | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 | 已验 |
| HTML | 部分 | 已验 | 不支持 | 已验 | 已验 | 部分 | 不支持 | 不支持 |
| CSS | 部分 | 部分 | 不支持 | 已验 | 部分 | 已验 | 不支持 | 不支持 |
| JSON | 部分 | 不支持 | 不支持 | 不支持 | 已验 | 已验 | 不支持 | 不支持 |
| YAML | 部分 | 不支持 | 不支持 | 已验 | 已验 | 已验 | 不支持 | 不支持 |
| XML | 部分 | 已验 | 不支持 | 已验 | 部分 | 已验 | 不支持 | 不支持 |
| Bash | 已验 | 部分 | 不支持 | 已验 | 已验 | 部分 | 不支持 | 不支持 |
| SQL | 不支持 | 不支持 | 不支持 | 部分 | 不支持 | 不支持 | 不支持 | 不支持 |
| Lua | 已验 | 已验 | 部分 | 已验 | 已验 | 已验 | 不支持 | 不支持 |

### 复现样本

表内的目标可以直接传给位置查询，箭头右侧为同一文件的行列。HTML、CSS、JSON、YAML 和 XML 的符号查询限于服务返回的大纲。

| 上游项目 | 定义跳转或源码样本 | 其他实测结果与限制 |
| --- | --- | --- |
| [google/uuid](https://github.com/google/uuid/tree/2d3c2a9) | `uuid.go:195:16` → `95:6` | `Parse` 有 4 个文件 21 处引用。调用者包含 `Scan`，下游含 `xtob`。可读取 `MustParse`。在 `57:27` 反查到 `builtin.go:317:6` 的接口 |
| [rustc-hash](https://github.com/rust-lang/rustc-hash/tree/d4175ce) | `src/lib.rs:111:15` → `97:8` | `add_to_hash` 有 7 处引用，调用者含 `write_u8`。在 `104:9` 看到下游 `hash_bytes`，在 `102:8` 找到 8 个实现。诊断有条件编译提示，未启用 Cargo 编译检查 |
| [cJSON](https://github.com/DaveGamble/cJSON/tree/6d9f244) | `cJSON.c:1229:14` → `1131:23` | `cJSON_ParseWithOpts` 有 1 处引用，调用者为 `cJSON_Parse`，下游含 `strlen`。普通函数实现查询为空。大纲从返回类型宏中间开始，读取时首行缺少前缀 |
| [TinyXML-2](https://github.com/leethomason/tinyxml2/tree/8224e42) | `tinyxml2.cpp:1115:20` → `1078:16` | 搜索 `ParseDeep` 出现 7 个候选，目标方法有 3 处引用、5 个实现，上游有 `Parse`，下游含 `Identify`。诊断报告 1 个未使用头文件警告 |
| [csharp-ls 样本](https://github.com/razzmatazz/csharp-language-server/tree/545a3e6/tests/CSharpLanguageServer.Tests/Fixtures/genericProject/Project) | `OutgoingCallsTest.cs:8:34` → `19:16` | `Helper` 两个调用者为 `Orchestrator` 和 `LocalHelper`。`5:17` 下游有 5 处，`SemanticTokenTest.cs:5:16` 找到 2 个实现。9 个文件检查出 5 个错误和 5 个警告，退出码 1 |
| [MDN](https://github.com/mdn/learning-area/blob/21973263ba859ff3477919087b488157f9d618a6/javascript/introduction-to-js-1/first-splash/number-guessing-game.html) | `number-guessing-game.html:70:14` → `92:16` | 可读取内联脚本的 `setGameOver`，有 2 处引用。诊断只验证了这一内联脚本样本 |
| [TinyXML-2 样式表](https://github.com/leethomason/tinyxml2/blob/8224e42/docs/doxygen.css) | `doxygen.css:392:31` → `5:1` | `body` 在 `391:1` 的规则可读。变量本身缺少可读范围，反查两处包含另一个主题中的声明 |
| [Bootstrap starter](https://github.com/twbs/examples/blob/c10264b/starter/package.json) | `source package.json:11:5` | `scripts` 配置块可定位、读取。定义和引用查询返回不支持 |
| [Unity YAML](https://github.com/DaveGamble/cJSON/blob/6d9f244/tests/unity/examples/example_3/target_gcc_32.yml) | `target_gcc_32.yml:20:13` → `6:37` | `compiler` 配置块可读。诊断返回未使用锚点的提示 |
| [LemMinX XSD](https://github.com/eclipse-lemminx/lemminx/blob/169d0c9/org.eclipse.lemminx/src/main/resources/schemas/catalog/catalog-1.1.xsd) | `catalog-1.1.xsd:21:33` → `11:23` | `11:26` 反查得到第 21、25 行。读取 `11:3` 可得完整 `simpleType` 元素。定义返回的属性值位置缺少独立声明范围 |
| [nvm](https://github.com/nvm-sh/nvm/tree/2c3c814) | `nvm.sh:60:11` → `21:1` | `nvm_echo` 反查 3 个文件共 425 处，包含其他脚本的同名定义作用域。只使用 Bash 服务内置诊断 |
| [sqls](https://github.com/sqls-server/sqls/blob/920fde7/internal/handler/testdata/format/select_basic.input.sql) | `select_basic.input.sql:3:16` → `2:41` | 仅跳转到当前文档中的子查询别名 `other`，未连接数据库。诊断列出 1 个未检查文件，错误、警告数均为 `null`，退出码 2 |
| [json.lua](https://github.com/rxi/json.lua/tree/dbf4b2d) | `json.lua:260:15` → `165:16` | `next_char` 有 10 处引用，实现在声明处查询为空。诊断有未使用局部变量的提示 |

### 启动、重复查询与并发

按项目依次测量。首查时 Daemon 和语言服务均未运行，安装包和上次查询的磁盘缓存保留。除 JSON 使用上表的 `source` 外均使用对应的 `def`。就绪时间是语言服务的握手和配置的等待条件，另计首次语义请求耗时。P50 和 P95 统计随后 20 次独立 CLI 进程的端到端耗时。并发吞吐量为 20 个客户端并发执行 40 次相同查询所测。每组的 60 次重复与并发查询均退出 0，前后 Daemon 和服务 PID 一致。

时间为毫秒，吞吐量为每秒请求数。常驻内存以 MiB 计，取并发前 `ps` 的单次 RSS，不含子进程，不能代表历史峰值。

| 语言 | 首查 | 就绪 | P50 | P95 | 并发吞吐 | Daemon RSS | 服务 RSS | 服务 PID |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Go | 406 | 86 | 6.08 | 11.05 | 574 | 11.8 | 106.1 | 41086 |
| Rust | 2011 | 1798 | 4.75 | 5.87 | 606 | 13.0 | 546.3 | 41189 |
| C | 183 | 157 | 5.11 | 6.40 | 600 | 12.1 | 65.8 | 41365 |
| C++ | 544 | 445 | 5.96 | 6.58 | 436 | 12.8 | 178.5 | 41452 |
| C# | 2575 | 595 | 9.48 | 14.00 | 573 | 12.6 | 246.3 | 41584 |
| HTML | 386 | 334 | 6.01 | 6.78 | 595 | 10.7 | 146.9 | 41681 |
| CSS | 149 | 100 | 6.55 | 7.46 | 486 | 14.1 | 102.5 | 41763 |
| JSON | 111 | 86 | 4.87 | 5.67 | 530 | 10.7 | 69.5 | 41842 |
| YAML | 213 | 183 | 5.22 | 5.83 | 613 | 10.9 | 89.4 | 41921 |
| XML | 113 | 76 | 5.05 | 6.58 | 689 | 12.3 | 39.5 | 42000 |
| Bash | 439 | 164 | 55.24 | 75.45 | 21 | 16.7 | 471.5 | 42084 |
| SQL | 65 | 43 | 5.52 | 6.15 | 652 | 10.5 | 27.1 | 42319 |
| Lua | 747 | 698 | 6.09 | 8.01 | 236 | 12.2 | 27.1 | 42650 |

另外停止 Go 样本的 Daemon 后，同时发出 20 个 `def`、`refs`、`callers`、`callees` 混合查询。403 ms 内全部返回，退出码均为 0，只有一次索引提示。状态中只有 Daemon PID 43198 和 gopls PID 43212。测量完成后已停止该样本的服务。
