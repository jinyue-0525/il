# il · 给 AI Agent 使用的无界面 IDE

在目标工作树里直接运行 `il`。Codex 和 Claude Code 可以用同一组命令查定义、引用、实现和调用链，读取源码，检查 Git 变更。查询由本机语言服务完成，无需启动 IDE、登录账号、商业订阅或云端代码分析 API。

**Rust 原生程序**同时提供 CLI 与 Daemon。安装 il 本身无需 Rust、Cargo、Node.js、npm、Python 或编辑器。首次查询按实际语言安装和启动服务，后续请求复用会话。JDK、Node.js、Go、Rust 和 .NET 等仅在对应第三方引擎需要时使用。需要 Git 才能使用工作树和变更诊断。请只导入可信项目，Maven、Gradle、MSBuild 等工具可能执行仓库中的构建逻辑或下载项目依赖。

## 安装与第一次查询

[il 0.2.0](https://github.com/jinyue-0525/il/releases/tag/v0.2.0) 是首个 Rust 原生正式版。下面的命令从 GitHub Release 下载当前平台的稳定版，核对 SHA-256 后安装。公开下载无需 GitHub 账号。也可使用 [Homebrew 或 npm](#构建与分发) 安装，任选一种方式即可。

### macOS · Apple Silicon / Intel

```sh
curl -fsSL https://raw.githubusercontent.com/jinyue-0525/il/main/install.sh | IL_CHANNEL=stable bash
export PATH="$HOME/.local/bin:$PATH"
il doctor
```

安装到 `~/.local/share/il/cli/il`，命令入口为 `~/.local/bin/il`。需要时补入 shell 启动文件。macOS 可能在首次启动新下载的可执行文件时执行额外检查。

### Windows · 原生 x64

Windows PowerShell 5.1 或 PowerShell 7 均可。脚本会更新当前终端及用户 PATH，不需要 WSL、Git Bash 或管理员权限。

```powershell
$env:IL_CHANNEL = 'stable'
irm https://raw.githubusercontent.com/jinyue-0525/il/main/install.ps1 | iex
il doctor
```

程序在 `%LOCALAPPDATA%\il\cli\il.exe`。支持中文目录、空格、盘符和文件 URI。Windows ARM64 可尝试系统的 x64 仿真，尚未验证原生 ARM64 全链路。

从预览版切换到正式版时，重新执行上方对应平台的安装命令。后续使用 `il update` 跟随稳定版。需要预览构建时可将 `IL_CHANNEL` 设为 `main`。离线安装可用 `IL_RELEASE_DIR` 指定含版本标记、平台归档和 `.sha256` 文件的目录。

两端均自动安装同一份 [Agent Skill](skills/il/SKILL.md) 到 `$CODEX_HOME/skills/il`（默认 `~/.codex/skills/il`）和 `~/.claude/skills/il`。新开 Agent 会话使 Skill 可见。进入项目直接执行，例如在 [Vue REPL](https://github.com/vuejs/repl/tree/59212b9) 中运行以下查询。

```sh
il def src/Repl.vue:110:9
il refs src/SplitPane.vue:1:1
il source changeViewSize
il callers changeViewSize --depth 2 --json
```

已有位置就直接传给对应命令。macOS 和 PowerShell 可用单引号包住签名与含空格的路径，cmd.exe 使用双引号。下载和索引进度写入 stderr。

## 服务与安装管理

| 命令 | 行为 |
| --- | --- |
| `il --version`、`il --help` | 显示产品版本或帮助 |
| `il languages` | 查看当前目录匹配的项目根、语言及文件计数，无需启动语言服务器 |
| `il servers` | 列出已安装服务、版本和活跃 PID |
| `il doctor` | 检查安装通道、Git、Skill 和项目需要的引擎。首次使用时可自动安装的引擎单独标记 |
| `il start [--server ID]` | 显式预热主要语言的服务。日常直接查询即可 |
| `il status [--all] [--verbose]` | 查看工作树、配置、Daemon、语言服务和索引信息。`--json` 含版本、活动数、最近访问时间、RSS 等 |
| `il stop [--server ID]` | 关闭当前工作树的指定服务或全部服务，保留磁盘索引 |
| `il stop --all` | 关闭当前用户的所有可协商 il 工作空间，会影响其他 Agent |
| `il install pyright` | 显式预装指定服务。即使关闭自动安装也可手动安装 |
| `il registry update` | 校验并更新受支持的 Mason 元数据，不替换运行中的服务 |
| `il update pyright`、`il uninstall pyright` | 更新或卸载单个引擎。升级不打断现有会话，运行中的引擎不能直接卸载 |
| `il update` | 按原安装渠道更新 CLI 和 Skill。`main` 安装默认继续跟踪验证构建 |
| `il uninstall` | 卸载当前安装，关闭可管理的本机会话，移除所属命令、托管依赖及 Skill 链接。保留源码仓库、用户配置、工作区索引和单独授权的引擎 |

### 版本和共享

普通热查询只发送一次业务 IPC。macOS 使用 Unix Domain Socket，Windows 使用 Named Pipe。一个工作树和一份配置对应一个活跃入口，多个 Agent 共用，服务按子项目和引擎分别排队。不同 worktree 隔离。主程序重编译后，协议和 Daemon 内容兼容时继续使用原进程。需要切换时先启动新进程，旧进程完成已有请求并释放资源。JDT LS 复用兼容的磁盘索引。stdio 连接不能跨进程迁移。历史 Node Daemon 仅出现在 `status --all` 中，等待自身空闲退出，新查询不向它发送 `languages`。

默认空闲 900 秒。用户数据在 `~/.local/share/il` 或 `%LOCALAPPDATA%\il`，本机 IPC 和工作区缓存在 `~/Library/Caches/il` 或 `%LOCALAPPDATA%\il\cache`。设计、交接和后续模块约定见 [SPEC](SPEC.md)，测量过程及限制见 [验证记录](VALIDATION.md)。

## 配置和扩展

默认不用写配置。只读取用户的 `~/.config/il/config.json` 或 `IL_CONFIG` 指定的配置，不执行仓库自带的服务器安装指令。下面的配置保留内置 Pyright 包，固定版本，关闭其他服务的自动下载，并禁用 SQL。

```json
{
  "idleSeconds": 900,
  "autoInstall": false,
  "disabled": ["sqls"],
  "servers": [
    {
      "id": "pyright",
      "version": "1.1.414",
      "autoInstall": true,
      "settings": { "python": { "analysis": { "diagnosticMode": "openFilesOnly" } } }
    }
  ]
}
```

服务按 `id` 覆盖。指定自己的 `command` 且省略 `package` 时使用本机命令。接入已有标准 LSP 可仅加配置，例如使用另一个本地 Pyright 版本，同时禁用内置入口。

```json
{
  "disabled": ["pyright"],
  "servers": [{
    "id": "team-python",
    "languages": { "py": "python", "pyi": "python" },
    "markers": ["pyproject.toml", "requirements.txt", "setup.py"],
    "command": ["pyright-langserver", "--stdio"],
    "readyDocument": "diagnostic",
    "diagnostics": "push"
  }]
}
```

- `filenames` 映射特殊文件名，`workspaceMarkers` 指定优先于当前模块的工作区标识，`auxiliary` 表示辅助语言，整个工作树共用一个服务且不随 `start` 预热，`env`、`settings` 和 `initializationOptions` 分别传启动环境、服务设置和初始化参数。`readyProgress` 指定等待完成的进度令牌，`readyDocument` 可用 `symbol` 或 `diagnostic`。`excludeMethods` 按实际 LSP 方法名禁用功能。
- 使用 `--server ID` 切换或限定服务。多项目按位置选择所属项目。按名称查询时，优先当前有根标记的项目和主要代码语言。需要查嵌套子项目时在对应目录执行。配置文件、标记语言等可直接给位置或指定服务。存在 `package.json` 不足以判定仓库使用 JavaScript。
- 新的托管服务需要在 [语言配置](crates/il/languages.json) 和 [受信安装目录](crates/il-installer/src/catalog.json) 中建立映射。注册表只接受已审核的来源与依赖结构。普通标准服务无需改 CLI、Daemon 或渲染器。特殊协议集中在 [LSP 适配](crates/il-lsp/src) 和 [启动配置](crates/il/src/code/provider.rs)。
- 默认 Java 使用 JDT LS、Lombok 和可用的 JDK 25+，Kotlin 使用 kotlin-analyzer。`IL_JDT_JAVA_HOME` 指定 JDT 运行时，`IL_JAVA_HOME` 指定项目 JDK，`IL_MAVEN_OFFLINE=1` 用本机 Maven 缓存。构建模型还受服务启动时的 `JAVA_HOME`、`GRADLE_USER_HOME` 和 `ANDROID_USER_HOME` 影响。
- 默认不安装、不启动、不检查 JetBrains 许可。仅在主动选择时运行 `il install jetbrains`，阅读本机协议并按提示处理授权，再将 `jetbrains` 设为 `true`。JetBrains 专有条款独立于免费开源的默认配置。

## 实测能力

`✓` 表示真实样本中验证成功，`△` 表示部分场景可用，`—` 表示该服务没有提供对应能力。表中记录具体引擎的结果。LSP 协议允许各种语言接入，每个服务实现的功能不同。各行以 macOS arm64 实测为主，Windows 的具体验证范围另见 [记录](VALIDATION.md)。

| 语言 | symbol | refs | impl | def | source | check | callers | callees |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Java | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Kotlin | ✓ | ✓ | ✓ | ✓ | ✓ | △ | △ | △ |
| Vue | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | △ | △ |
| TypeScript | ✓ | ✓ | ✓ | ✓ | △ | ✓ | ✓ | ✓ |
| JavaScript | ✓ | ✓ | ✓ | ✓ | ✓ | △ | ✓ | ✓ |
| Python | ✓ | ✓ | — | ✓ | ✓ | ✓ | ✓ | ✓ |
| Go | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| Rust | ✓ | ✓ | ✓ | ✓ | ✓ | △ | ✓ | ✓ |
| C | ✓ | ✓ | △ | ✓ | △ | ✓ | ✓ | ✓ |
| C++ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| C# | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| HTML | △ | ✓ | — | ✓ | ✓ | △ | — | — |
| CSS | △ | △ | — | ✓ | △ | ✓ | — | — |
| JSON | △ | — | — | — | ✓ | ✓ | — | — |
| YAML | △ | — | — | ✓ | ✓ | ✓ | — | — |
| XML | △ | ✓ | — | ✓ | △ | ✓ | — | — |
| Bash | ✓ | △ | — | ✓ | ✓ | △ | — | — |
| SQL | — | — | — | △ | — | — | — | — |
| Lua | ✓ | ✓ | △ | ✓ | ✓ | ✓ | — | — |

`check --changed` 会对比声明，把受影响的未改动 Java、Kotlin、Vue、TS 和 JS 文件一并诊断，[规则见 SPEC](SPEC.md#变更检查)。kotlin-analyzer 不报告无法解析的名称，Kotlin 请以构建结果为准。

见 [服务清单和许可证](LANGUAGE-SERVERS.md)、[Vue、TS、JS、Python 样本](WEB.md) 和 [其余引擎的逐项输出、耗时、RSS](RUST-SERVERS.md)。本轮**未验证 Java/Kotlin 混合项目的跨语言查询**。不得据此排除另一种语言中的引用、调用者或实现。

## JSON 和退出码

`--json` 的 stdout 为单一对象。代码命令顶层为 `command`、`code`、`results`，诊断另有 `summary`。每个项目包含 `root`、`status` 以及适用的 `data`、`candidates`、`notes`、`problems`。位置为 `path`、`line`、`column`，项目路径相对该项 `root`。`servers` 保留结果来源。调用边的 `site` 为调用位置，`node.location` 为声明位置，`cycle` 和 `boundary` 标明回环和依赖边界。

| 退出码 | 含义 |
| --- | --- |
| 0 | 已完成。已查询目标的引用、实现或调用为空时也可能返回 0 |
| 1 | 目标或符号未找到、存在歧义，或诊断发现错误 |
| 2 | 参数、服务、索引、能力或覆盖出现问题。保留其他项目与服务已确认的结果 |

`partial`、`unsupported`、`not-ready` 和 `failed` 不代表没有引用或没有错误。没有任何文件完成诊断时，错误和警告统计为 `null`。同一路径的多服务检查在总计中去重。

## 8 条代码命令的兼容约定

Codex 和 Claude Code 使用相同的命令、参数和输出。各语言的可用性和验证场景见上表。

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
| P0 | `il check --changed` | 本次变更有哪些静态问题？ | 收集当前工作树中已暂存、未暂存和未跟踪的已识别源文件，去重并排除已删除文件。按语言和项目分发诊断，列出位置、级别、消息，分语言统计后汇总。未检查的文件和原因单列 |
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


## 常见问题

**首次查询为何较慢？** 第一次可能包含发行包下载、构建模型导入和索引。查看 `il status --verbose` 可区分启动、等待独占索引与就绪。首次语义请求仍可能在初始化完成后等待索引。

**依赖位置如何复用？** 直接将文本位置 `'il://标识/文件名:行:列'` 传给 `il source`。原始 URI 记录在本机缓存中，清理后需重新执行定义查询。JSON 保留原始 URI。缺少源码时是否能阅读反编译内容取决于服务。

**刚修改的文件为何找不到？** 先确认已写盘，检查 `il languages`、工作树、Git 忽略规则和服务选择。导入描述更改会使相关会话重启。文件事件或第三方索引有延迟时，不要将暂时的空结果用作删除代码的依据。

**离线时能否查询？** 已安装服务不需要刷新注册表。项目自身仍需具备必要的依赖和构建缓存。`il check --changed` 只检查变化的受支持文件，不能替代项目构建和测试。

## 构建与分发

源码开发需要 Rust 工具链及本机 C 编译器来编译语法库。普通用户直接安装原生文件。

```sh
cargo build --locked --release -p il
./target/release/il setup
```

Windows 使用 `.\target\release\il.exe setup`。命令指向当前构建目录，请保留该目录。运行 `cargo fmt --all`、`cargo check --workspace` 和 `cargo clippy --workspace --all-targets -- -D warnings` 检查项目。

[构建流程](.github/workflows/release.yml) 手动运行只生成验证件。版本标签构建 `il-darwin-arm64.tar.gz`、`il-darwin-x64.tar.gz`、`il-win32-x64.tar.gz`、校验值、原生版标记、Homebrew 公式和 `il.tgz`。发布仅由版本标签触发，npm 使用 Trusted Publishing，Homebrew tap 继续同步最新正式公式。使用包管理器安装时，选择下列命令之一。

```sh
brew install jinyue-0525/tap/il
npm install -g @jinyue-0525/il
```

npm 仅负责分发，须允许该可信包的 postinstall 选择本机二进制并执行 setup。安装完成后命令直接执行原生程序。项目采用 [Apache-2.0](LICENSE)，上游改编见 [NOTICE](NOTICE)。
