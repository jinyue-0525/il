# il · 给 Codex 和 Claude Code 用的无界面 IDE

在项目目录里运行 `il`，让 Agent 直接查定义、找引用、追踪调用链、阅读依赖源码和检查变更。首版交付 8 条只读代码命令及 `start`、`status`、`stop` 服务管理命令，无需打开 IDEA 或 VS Code。

**首版只支持 Java 和 Kotlin，默认使用完全开源的本地语言服务。** 安装、启动和日常查询都无需 JetBrains 账号、试用或商业订阅。语言服务在本机执行，不依赖云端分析 API，也不按查询次数计费。Codex 和 Claude Code 自身的模型用量另计。

## 安装与第一次查询

支持 Windows 10/11 x64、Apple Silicon 和 Intel Mac。两端共用 8 条查询命令、服务管理、JSON 输出和 Agent Skill。先准备 Git，业务项目所需的 Maven、Gradle 和目标 JDK 沿用项目配置。

### Windows 一键安装

在 Windows PowerShell 5.1 或 PowerShell 7 执行，不需要 WSL、Git Bash、管理员权限或开发者模式。

```powershell
irm https://raw.githubusercontent.com/jinyue-0525/il/main/install.ps1 | iex
```

Windows 支持已进入 `main`，尚未发布到 npm 或 GitHub Release。脚本下载公开仓库的 `main` 源码，按锁文件安装依赖并在本机构建，按用户安装到 `%LOCALAPPDATA%\il`，校验安装包和运行时，将 `bin` 加入用户 PATH，并运行 `il doctor`。已有 x64 Node.js 22.18+ 时复用它，否则安装独立的 Node.js 24 和 npm。Windows 原生包面向 x64。Windows 11 ARM 设备需依靠系统的 x64 仿真，原生 ARM64 Node 不能加载当前语法解析器。

在 PowerShell 中使用单引号包住方法签名或含空格的位置。在 cmd.exe 中使用双引号。支持盘符绝对路径、反斜线和正斜线，输出统一为可复用的正斜线相对路径。

```powershell
il symbol selectUserById
il refs 'ISysUserService#selectUserById'
il callers 'ISysUserService#selectUserById' --depth 2 --json
il check --changed
```

### macOS 一键安装

```sh
curl -fsSL https://raw.githubusercontent.com/jinyue-0525/il/main/install.sh | bash
```

脚本下载 [最新稳定版](https://github.com/jinyue-0525/il/releases/latest) 并校验 SHA-256。已有 Node.js 22.18+ 时直接使用，否则在用户目录安装独立的 Node.js 24。命令位于 `~/.local/bin/il`。若该目录不在 PATH 中，脚本会更新当前 shell 的启动文件。重新打开终端或执行 `export PATH="$HOME/.local/bin:$PATH"` 即可。

### npm

已发布的 npm 版本 `0.1.1` 仅支持 macOS。Windows 请使用上方 PowerShell 一键安装或从源码安装。macOS 已有 Node.js 22.18+ 和 npm 时，直接安装 [@jinyue-0525/il](https://www.npmjs.com/package/@jinyue-0525/il)。

```sh
npm install -g @jinyue-0525/il
il doctor
```

若 PowerShell 的执行策略限制了 npm 生成的脚本，可使用 `npm.cmd`、`il.cmd`。如果 npm 提示安装脚本权限或全局禁用了安装脚本，运行 `il doctor` 会在首次使用时配置引擎和 Skill。也可直接安装 GitHub Release 里的同一份 npm 包，执行 `npm install -g https://github.com/jinyue-0525/il/releases/latest/download/il.tgz`。

### Homebrew（macOS）

```sh
brew tap jinyue-0525/tap
brew trust --formula jinyue-0525/tap/il
brew install jinyue-0525/tap/il
il doctor
```

Homebrew 7 需要显式添加 tap 并信任具体公式。较早版本若没有 `brew trust`，可跳过该行。[Homebrew 公式](https://github.com/jinyue-0525/homebrew-tap/blob/main/Formula/il.rb) 提供 Node.js 运行时。在首次调用时，il 会在当前用户目录中完成语言服务和 Skill 配置。

### 从源码安装

```sh
git clone https://github.com/jinyue-0525/il.git
cd il
npm ci
npm run build
npm run setup
il doctor
```

从源码安装需要 Node.js 22.18+ 和 npm。构建会先清空 `dist`。命令和 Skill 链接到当前仓库，请保留仓库。Windows 运行 `npm run setup` 后，新开的终端会读取更新后的用户 PATH。

### 依赖和 Skill

安装器将 JDT LS、[Lombok](https://projectlombok.org/) 和 kotlin-analyzer 下载到用户目录（Windows 为 `%LOCALAPPDATA%\il`，macOS 为 `~/.local/share/il`），逐个校验 SHA-256。未找到能运行 JDT LS 的 JDK 25+ 时会下载独立的 Eclipse Temurin 25，不修改系统 JDK 和业务项目依赖。il 通过 Java 直接启动 Eclipse，保留 Lombok 生成成员的解析支持。

[通用 Skill](skills/il/SKILL.md) 自动链接到 Codex 的 `$CODEX_HOME/skills/il`（默认 `~/.codex/skills/il`）和 Claude Code 的 `~/.claude/skills/il`，Windows 使用目录联接，macOS 使用符号链接，两者随 il 更新。安装后可新开一个 Agent 会话。只在可信项目中使用，导入模型可能执行仓库构建工具的模型导出和依赖下载，代码分析在本机完成。

### 使用与维护

| 命令 | 用途 |
| --- | --- |
| `il --version` | 显示已安装的版本 |
| `il doctor` | 检查当前通道、系统、Git、运行时、语言服务以及 Skill 链接 |
| `il update` | 从原安装通道升级 CLI、语言服务版本和 Skill。源码方式执行快进拉取并重新构建 |
| `il uninstall` | 按原安装通道移除 il、所管理的运行时与默认引擎和 Skill 链接。保留源码仓库、用户配置、索引和单独安装的 JetBrains 服务 |

更新和卸载会先停止本机 il 会话，影响共用会话的其他 Agent。需要释放索引占用的磁盘空间时，可在停止所有会话后自行清理本机缓存目录。切换安装方式建议先运行 `il uninstall`。

切换到目标项目，直接执行查询。例如下面从一条接口方法找到调用者。

```sh
il symbol selectUserNameById
il refs 'UserService#selectUserNameById'
il callers 'UserService#selectUserNameById' --depth 2 --json
il check --changed
```

已有位置时可以直接传 `路径:行:列`。项目内的位置相对项目根，行列从 1 开始，列按 UTF-16 计。依赖源码的文本位置形如 `il://标识/文件名:行:列`，整体加单引号传给 `il source` 即可。短位置依赖本机缓存中的映射，重启服务后仍可用。清理缓存后需重新查定义。`--json` 保留原始 URI。下方 [8 条代码命令](#8-条代码命令的兼容约定) 和 [Agent 使用流程](#agent-使用流程) 包含更多用法。

### 服务管理

| 命令 | 作用 |
| --- | --- |
| `il start` | 预热当前项目的相关服务，正常查询按需启动 |
| `il status` | 查看 PID、就绪耗时、启动状态和能力 |
| `il status --all` | 查看所有 il 工作空间 |
| `il stop --server jdtls` | 只关闭当前项目的 Java 会话 |
| `il stop` / `il stop --all` | 关闭当前项目或所有 il 会话，保留磁盘索引 |

代码查询和服务管理命令可加 `--server ID` 限定服务。省略时，位置查询按文件选服务，符号查询合并相关服务，跨语言引用和调用者可由其他服务补充。默认空闲 900 秒后回收，每 5 秒检查一次。切换 worktree 后在对应目录执行即可。Windows 使用命名管道，本机缓存位于 `%LOCALAPPDATA%\il\cache`。macOS 使用 Unix Socket，缓存位于 `~/Library/Caches/il`。kotlin-analyzer 还管理自己的依赖与项目模型缓存。

### 结构化结果

`--json` 将同一次查询输出为一个对象。顶层 `command`、`code`、`results` 表示命令、退出码和项目结果。诊断另含 `summary`。每个项目记录 `root`、`status` 和适用的 `data`、`candidates`、`notes`、`problems`。位置对象使用 `path`、`line`、`column`，其中 `path` 可以是原始 URI。符号、引用和调用边保留 `servers`。调用边的 `site` 是调用位置，`node.location` 是节点位置，`cycle` 表示回环，`boundary` 表示项目外依赖。

| 状态 | 如何理解 |
| --- | --- |
| `ok` / `empty` | 查询已完成或在已查询范围内无匹配。仍需留意 `notes` 中的覆盖限制 |
| `ambiguous` | 多个候选，按签名或位置选择 |
| `partial` | 部分服务或文件未完成，保留成功部分并列出原因 |
| `unsupported` / `not-ready` / `failed` | 分别表示能力缺失、未就绪或执行失败 |

退出码 0 表示查询完成，包括已确认的零引用。1 表示未定位到目标、存在歧义或诊断发现错误。2 表示参数、服务、导入或部分执行失败。一种语言没有完成任何文件的诊断时，对应错误和警告计数是 `null`。默认文本把覆盖提示写到标准错误，便于管道使用。

### 代码与扩展

[架构规格](SPEC.md) 定义模块边界。入口 [cli.ts](src/cli.ts) 先识别命令，再由命令决定是否发现项目。[注册表](src/registry.ts) 关联输入、处理器和结构化结果。[core](src/core) 只管理请求、工作空间、资源生命周期和本机进程通信，语言适配和文件清单归 [Code](src/modules/code)。声明签名、字段和方法范围由 JVM 适配器使用 Tree-sitter 语法树补充。引用、实现和调用边来自语言服务。两个 Agent 可以同时查询不同服务，同一服务内按顺序同步文档。

增加命令时在所属模块声明输入、输出与处理器，在注册表绑定标识，在 CLI 增加参数和渲染。标准 LSP 先用配置接入。需要专有就绪信号或虚拟源码协议时实现 [LanguageServerProvider](src/modules/code/provider.ts)。本项目代码采用 [Apache-2.0](LICENSE)，上游改编见 [NOTICE](NOTICE)，单独安装的服务保留各自许可证。

### 后续扩展范围

本轮只调整已有实现。Debug、HTTP、Run、Profile、MCP、自动重构和新语言留到相应需求落地时再开发。无需提前创建空模块、插件 SDK、事件总线或独立微服务。

后续在开发环境中优先打通一次完整调试。先设置断点并异步发送 HTTP 请求，命中断点后查看堆栈与变量，再继续执行并取回响应。请求尚未返回时，调试控制必须可用。会话标识、资源归属和依赖关系见 [SPEC.md](SPEC.md#后续模块的接入约定)。

## 引擎选择

| 文件 | 默认语言服务 | 开源协议 | 重点能力 |
| --- | --- | --- | --- |
| Java · `.java` | [Eclipse JDT LS](https://github.com/eclipse-jdtls/eclipse.jdt.ls) | [EPL-2.0](https://github.com/eclipse-jdtls/eclipse.jdt.ls/blob/main/LICENSE) | Maven 和 Gradle 导入、引用与实现、调用层级、依赖源码和诊断 |
| Kotlin · `.kt` | [kotlin-analyzer](https://github.com/bash-spbu/kotlin-analyzer) | [Apache-2.0](https://github.com/bash-spbu/kotlin-analyzer/blob/main/LICENSE) | Kotlin 符号、类型推断、调用层级、依赖导航和诊断 |

**JetBrains 只在用户明确启用时使用。** 配置文件默认为 `~/.config/il/config.json`，可通过 `IL_CONFIG` 指定路径。省略 `jetbrains` 或设为 `false` 时走上表，只有显式设为 `true` 时才由 IntelliJ Server 统一处理 Java 和 Kotlin。切换引擎后仍使用相同的 8 条命令。

- 默认安装不捆绑或下载 IntelliJ Server，查询时不启动它、不检查其许可。即使本机已安装 JetBrains，也不自动切换。默认服务缺失或能力不足时，标明受影响的语言、服务及原因。
- 选用 JetBrains 时，单独处理安装、用户协议和[授权](https://www.jetbrains.com/help/intellij-vscode/Register.html)。授权问题只影响选用该服务的项目。JetBrains 专有的就绪通知、路由和虚拟文档协议留在其适配器内。
- 两个开源服务各自维护索引。Java 和 Kotlin 之间的跳转、反向引用和调用链需要逐方向核实。若只能解析到依赖字节码或部分调用点，展示已确认的位置和覆盖范围，不能据此断言没有其他调用。

其他语言沿用 `servers` 配置与 [语言适配器边界](SPEC.md#代码智能与语言扩展)。首版不预装其他语言服务。

### 配置示例

默认无需配置。以下内容等价于启用开源服务，并将空闲时间设为 15 分钟。

```json
{
  "jetbrains": false,
  "idleSeconds": 900
}
```

服务条目按 `id` 覆盖同名配置。可指定 `env`、`settings`、`initializationOptions`。启动命令为可执行文件和参数组成的数组，使用标准输入输出。以下是已实测的备选 [pepegar/ktlsp](https://github.com/pepegar/ktlsp) 接法，需先将对应可执行文件放入 PATH。将配置保存到单独文件，再用 `IL_CONFIG=/绝对路径/ktlsp.json il refs 'Book#label'` 临时切换。`readyProgress` 等待指定的 LSP 进度令牌结束。通用服务未配置该信号时以初始化完成为协议就绪点，无法推断其内部索引进度。

```json
{
  "disabled": ["jdtls", "kotlin-analyzer"],
  "servers": [{
    "id": "ktlsp",
    "command": ["ktlsp"],
    "languages": { "java": "java", "kt": "kotlin" },
    "markers": [".git", "settings.gradle", "settings.gradle.kts"],
    "readyProgress": "ktlsp/index"
  }]
}
```

| 环境变量 | 用途 |
| --- | --- |
| `IL_CONFIG` | 选择用户控制的配置文件，可为不同项目指定不同配置 |
| `IL_JDT_JAVA_HOME` | JDT LS 运行时，自动查找 JDK 25 或更高版本，缺失时使用独立安装的 Temurin |
| `IL_JAVA_HOME` | 项目 JDK。未指定时读取 Maven 根 POM 的 Java 版本属性，再使用 JAVA_HOME 或系统 JDK。Windows 支持 JAVA_HOME_17_X64 等版本变量和 PATH 中的 javac |
| `IL_MAVEN_OFFLINE=1` | 让 JDT LS 用本地 Maven 缓存导入，不改变 kotlin-analyzer 的 Maven 导出 |

环境变量在服务启动时生效。更换 JDK 或调整构建工具环境时先运行 `il stop`。若要使用可选的 JetBrains，在源码仓库单独执行 `npm run server`，阅读安装目录的协议，按输出由本人确认并办理授权，最后在选用它的配置中设置 `{"jetbrains":true}`。默认安装和启动不检查其授权。

## 本机验证与限制

2026-12-17 在 macOS 27.0.1 arm64、Node 26.10.0 上实测。JDT LS 1.64.0 使用 Corretto 25，项目 JDK 17。kotlin-analyzer 1.3.0 使用 Maven 或 Gradle 导出模型。运行时均使用 stdio、实际根目录 URI、工作区列表与 UTF-16。Java 等待 `ServiceReady`，Kotlin 等待 `kotlin-analyzer/ready/` 对应的进度开始。两者均提供符号、定义、引用、实现、调用层级。Java 推送诊断，Kotlin 拉取诊断。

| 工作区 | 首次及重复查询 | 稳定后服务进程 RSS |
| --- | --- | --- |
| 真实 Java Maven 多模块 | 新 JDT 数据目录，已有 Maven 缓存并启用离线导入。PID 80834 导入 9.11 秒，首次跨模块 CLI 19.75 秒，重复 198 毫秒 | 约 1.38 GiB |
| 真实 Kotlin Android Gradle | 首次导出及索引 18.87 秒。复用模型后 PID 80884 就绪 434 毫秒，首次 CLI 814 毫秒，重复 77 毫秒 | 约 42 MiB |
| 独立 Java Gradle 双模块 | 新数据目录首次跨模块 CLI 8.12 秒，定位到 `Renderer.java:12:26` | 未单独采样 |
| 独立 Java/Kotlin Maven 双模块 | 新 JDT 数据目录到首次引用 4.21 秒，重复请求 39–48 毫秒。Kotlin 首次含 Maven 依赖下载 53.77 秒，重复请求约 1 毫秒 | 暖会话约 919 MiB 和 27 MiB |

CLI 时间包含进程、传输与渲染。协议请求时间来自同一会话的连续调用。RSS 是单次采样，不含 Gradle、Maven、Node 进程和峰值。语言服务报告就绪后，第一次语义查询仍可能等待索引。

- **Java**　接口 `UserService.java:21:12` 找到另一模块的 `UserNameTranslationImpl.java:23:32`，实现为 `SysUserServiceImpl.java:636:19`。临时项目中的递归调用能标记并终止分支。
- **Kotlin**　`WebBook.kt:66:17` 反查到 `32:21`、`63:16`。独立项目中顶层函数 `Label.kt:6:5` 反查到另一模块的 `Book.kt:4:61`。接口 `Label#label` 找到 Kotlin 与 Java 两个实现。
- **混合项目**　`Book.kt:4:54` 指向 `Title.java:6:12` 的 String 重载，另一个 Int 调用指向 `9:12`。调用者可沿 Java 接口到 Kotlin 方法再到顶层函数。反方向的 `Printer.java:19:21` 调用未编译的 Kotlin 类时，JDT LS 未定位到声明，kotlin-analyzer 也没有收录该 Java 调用。Java 诊断可能出现 `Book cannot be resolved to a type`。不能据此排除 Java 入口。
- **源码**　Java 和 Kotlin 都定位到 Commons Lang 3.17.0 的 `StringUtils.capitalize`，分别经 `jdt://` 和 `kotlin-analyzer-library://` 读到源码第 537 行，`source` 只输出对应方法。无源码时依赖服务能否提供反编译内容。Kotlin 标准库的 `trim()` 曾跳到带谓词参数的重载，依赖重载需对照调用签名。
- **修改与诊断**　独立工作区中外部修改两种语言的已打开文件，单靠磁盘改写仍是旧引用，重读并发送 `didChange` 后下一次请求可见。新增和删除文件也已验证。Java 的 `Printer.java:9:28` 报未定义方法 `capitalizeMissing`，Kotlin 的 `Book.kt:6:29` 报 `syntax error`，恢复后对应错误消失。Kotlin 诊断较保守，实测有类型不匹配未报。缺少 JDT LS 时保留 Kotlin 结果并列出未检查的 Java 文件。
- **并发**　并发首查共用一组服务。Java 索引期间 Kotlin 定位 79 毫秒，状态查询正常。单独停止 Java 不影响 Kotlin PID。改动 POM 后两个服务分别在下次使用时重新导入。worktree 按真实路径隔离，本次未单独建立第二个 worktree 验证。
- **其他引擎**　pepegar/ktlsp 0.1.0 能反查到上述 Java 调用，但定义返回接口与实现两个候选，调用层级仍漏掉 Java 调用者。[winlogon/ktlsp](https://codeberg.org/winlogon/ktlsp) 只调研了协议与源码。JetBrains 可选路径未接受协议或激活，未做语义验收。

## 常见问题

**为什么第一次查询慢？** 首次导入可能下载依赖。用 `il status` 区分索引中、就绪和失败。若 Maven 或 Gradle 导入失败，检查项目 JDK、仓库网络和缓存。默认查询无需打开编辑器。导入不主动调用项目的编译和测试命令。

**为何查不到文件或最新修改？** 从聚合 POM 或 Gradle settings 所在目录运行。首次建立清单后使用文件系统事件增量同步。常用构建描述变更会让对应 JVM 会话在下次查询时重新导入。若仓库生成了新的源码目录、发生大规模切换或文件系统漏报，用 `il stop` 后再查。用户之前未保存到磁盘的编辑不可见。

**如何报告不完整的结果？** 请保留 `notes` 和 `problems`，注明服务、方向和未检查文件。调用树只沿服务给出的直接调用展开，项目外依赖作为边界。反射、代理和配置路由需要额外的运行证据。

**如何查看 Kotlin 局部函数？** 用标识符位置查询 `source` 和 `refs`。kotlin-analyzer 1.3.0 对局部函数可能不返回调用层级项，此时 `callers` 和 `callees` 报告 `unsupported`。形如 `::openAnime` 的函数引用不代表直接调用。

## 8 条代码命令的兼容约定

Codex 和 Claude Code 使用相同的命令、参数和输出。8 条命令分别验收 Java 和 Kotlin，混合查询单列结果。可选引擎的成功结果不能替代默认引擎的验证。

### 输入和输出约定

- 在目标仓库的工作目录中运行。查询前向对应服务同步 Agent 最近写入磁盘的修改。
- **位置**写成 `相对路径:行:列`，例如 `web/src/main/java/demo/ChargeController.java:86:23`。行列从 1 开始，指向标识符。查询结果中的位置可以原样传给下一条命令。
- **符号**可以是类名、全限定类名或方法，如 `'ChargeService#charge'`。同名类或重载出现多个候选时，列出完整签名及声明位置供选择。可以改用 `'demo.ChargeService#charge(demo.ChargeRequest)'` 或直接传位置。Kotlin 顶层函数按包名和函数名展示，如 `demo.billing.calculateFee`，可直接使用 `il symbol` 返回的声明位置查询，无需猜测 JVM 生成的类名。
- 默认输出紧凑文本，优先显示签名、项目相对路径、行列和一行相关代码。区分查无结果、索引未就绪和服务端不支持。后两种情况不能报告为零引用或零错误。

### 命令与交付标准

| 优先级 | 用法 | Agent 想回答的问题 | 结果应包含 |
| --- | --- | --- | --- |
| P0 | `il symbol <关键词>` | 只有名称，相关类、接口、方法、字段、Kotlin 函数或属性在哪里？ | 候选类型、全限定名称或签名、声明位置。保留同名候选 |
| P0 | `il refs <符号或位置>` | 哪些地方使用了它？ | 按文件列出引用位置和代码片段，统计文件数与引用数，排除声明和无关重载 |
| P0 | `il impl <符号或位置>` | 这个接口或抽象方法有哪些实现？ | 每个实现的类名、方法签名和声明位置，保留多个实现 |
| P0 | `il def <位置>` | 这一处调用具体引用了哪个声明？ | 解析后的声明签名及位置。依赖中的声明保留可进一步查询的 URI |
| P0 | `il source <符号或位置>` | 这个类或方法的代码是什么？ | 来源、签名和对应源码。方法只输出该方法，区分项目源码、依赖源码和反编译内容。仅拿到 URI 时明确说明内容不可读 |
| P0 | `il check --changed` | 本次变更有哪些静态问题？ | 收集当前工作树中已暂存、未暂存和未跟踪的 `.java` 与 `.kt` 文件，去重并排除已删除文件。按语言和项目分发诊断，列出位置、级别、消息，分语言统计后汇总。未检查的文件和原因单列 |
| P1 | `il callers <方法或位置> [--depth N]` | 谁调用了这个方法？ | 从目标向上展开调用者，标出每条边的调用位置 |
| P1 | `il callees <方法或位置> [--depth N]` | 这个方法调用了谁？ | 从目标向下展开被调用的方法，标出每条边的调用位置 |

调用树默认展开 1 层，`--depth 2` 表示从根方法沿调用关系走两步。遇到递归时标记回环并停止该分支。[LSP 调用层级协议](https://github.com/microsoft/language-server-protocol/blob/gh-pages/_specifications/lsp/3.17/language/callHierarchy.md) 先用 `textDocument/prepareCallHierarchy` 定位方法，再按方向调用 `callHierarchy/incomingCalls` 或 `callHierarchy/outgoingCalls`。检查当前服务器是否提供这项能力。普通引用可能包含方法引用等非直接调用，不能直接当作调用树。

## Agent 使用流程

### 1. 改业务规则前，先划定影响范围

用户只要求去掉门诊收费的组合支付开关，住院结算保持原样。先搜索配置项，再用返回的签名找引用。

```bash
il symbol isCombinationEnabled
il refs 'demo.PaymentConfig#isCombinationEnabled()'
```

示例输出

```text
demo.PaymentConfig#isCombinationEnabled()  ·  2 处引用，2 个文件
op/src/main/java/demo/ChargeServiceImpl.java:42:20    if (config.isCombinationEnabled()) {
ip/src/main/java/demo/InpatientService.java:91:20     if (config.isCombinationEnabled()) {
```

两个模块都读此开关。继续确认门诊接口对应的实现，以及有哪些入口会受影响。

```bash
il impl 'demo.ChargeService#charge(demo.ChargeRequest)'
il callers 'demo.ChargeService#charge(demo.ChargeRequest)' --depth 2
```

Agent 对照业务规则区分要改的门诊路径和需保留的住院路径。若开关由多个业务共用，保留其他业务依赖的配置。修改后再次查询引用，确认剩余使用点符合预期。

### 2. 从入口追到第三方 JAR

排查收费请求经过哪些服务、最终调用 SDK 的哪个重载。先查下游，再把调用点的位置传给 `def` 和 `source`。

```bash
il callees 'demo.ChargeController#charge' --depth 3
il def op/src/main/java/demo/SettlementService.java:68:19
il source op/src/main/java/demo/SettlementService.java:68:19
```

若调用树停在接口，用 `il impl` 获取候选实现，再从对应实现继续向下查。回报时列出入口、关键调用位置、SDK 签名和源码来源。动态代理、反射和配置路由的实际执行路径需要结合运行证据确认。

### 3. 在 Java 和 Kotlin 之间追踪同一笔退费

假设 Java 控制器调用 Kotlin 的 `RefundService.refund`，该方法调用 Java 的 `LedgerWriter.record`。先沿调用点查看两端的声明，再反查引用。

```bash
il def web/src/main/java/demo/RefundController.java:36:23
il refs 'demo.RefundService#refund'
il def billing/src/main/kotlin/demo/RefundService.kt:52:22
il callers 'demo.LedgerWriter#record' --depth 2
```

理想结果是第一条落到 `RefundService.kt`，第二条找回 `RefundController.java:36`，第三条落到 `LedgerWriter.java`，第四条依次列出 Kotlin 退费方法和 Java 控制器。如果 JDT LS 只定位到编译后的 Kotlin 类，或 kotlin-analyzer 没有收录 Java 调用者，分别注明缺失的方向和层级，保留已确认的调用点。

### 4. 改完代码，检查当前工作树

在项目规则允许静态检查时，于实际修改所在的 worktree 执行一次。

```bash
il check --changed
```

示例输出

```text
op/src/main/java/demo/ChargeServiceImpl.java:128:32  error  找不到方法 getPaymentType()
Java    · JDT LS           2 个文件，1 个错误，0 个警告
Kotlin  · kotlin-analyzer  1 个文件，0 个错误，0 个警告
合计    · 已检查 3 个文件，1 个错误，0 个警告
```

Agent 根据位置定位问题，对照本次改动判断归属。若工作树已有用户修改，避免顺手修改无关问题。某个服务不可用时保留另一服务的结果，标明未检查的文件。静态诊断不等于 Maven 或 Gradle 构建结果，`il check` 不主动运行项目构建或测试命令。

### 5. Codex 与 Claude Code 协作

例如 Codex 修改门诊收费逻辑，Claude Code 审查影响范围。两者在同一工作目录时复用该项目索引，审查方在文件落盘后用 `il refs` 和 `il callers` 核对剩余引用与受影响入口。若分别使用不同 worktree，审查方应在包含待审改动的工作树中查询。交接时传递方法签名、相对路径和待确认的问题，无需粘贴整份源码。

## 发布维护

维护者更新 `package.json` 和锁文件中的版本后，推送与版本匹配的 `v*` 标签。[Release 工作流](.github/workflows/release.yml) 用锁定依赖构建 `il.tgz`、Windows x64 和两种 macOS 架构的完整归档、SHA-256 文件和 `il.rb`。本地执行 `npm run release` 可将相同格式的产物写到 `release/`。

[Tap 工作流](https://github.com/jinyue-0525/homebrew-tap/actions/workflows/update-il.yml) 每 6 小时同步最新稳定版的公式，也可手动触发。npm 已将本仓库的 `release.yml` 设为 Trusted Publisher，仓库变量 `NPM_TRUSTED_PUBLISHING=true` 开启 GitHub OIDC 发布。后续标签会把同一份 `il.tgz` 发布到 npm。

## 参考资料

- [Netflix 的实验与进程复用方案](https://blog.jetbrains.com/ai/2026/10/how-netflix-made-ai-coding-agents-more-efficient/) 说明为何要保持索引可用。其效率数字不作为本机验收门槛。
- [JetBrains 官方 Neovim 客户端](https://github.com/JetBrains/intellij-lsp.nvim) 仅供可选适配器参考，包括 macOS 发行包、项目导入和虚拟源码读取。
- [LSP 规范](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/) 用于核对请求、位置编码与文档同步行为。
