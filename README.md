# il · 给 Codex 和 Claude Code 用的无界面 IDE

在项目目录里运行 `il`，让 Agent 直接查定义、找引用、追踪调用链、阅读依赖源码和检查变更。首版交付 8 条只读代码命令及 `start`、`status`、`stop` 服务管理命令，无需打开 IDEA 或 VS Code。

**首版只支持 Java 和 Kotlin，默认使用完全开源的本地语言服务。** 安装、启动和日常查询都无需 JetBrains 账号、试用或商业订阅。语言服务在本机执行，不依赖云端分析 API，也不按查询次数计费。Codex 和 Claude Code 自身的模型用量另计。

**接手开发**　先读 [架构规格](SPEC.md)，再按下节调整现有实现。下文区分本轮目标与后续能力，示例中的类名、路径、行号和输出仅用于说明预期行为。

## 本轮架构调整

保留 Node.js、TypeScript、本机 Unix Socket、现有语言适配器和跨模块查询逻辑。在当前分支上渐进调整，已完成的部分按验收标准核对，无需从头开发。保留既有命令拼写、参数、默认文本、退出码、`--server` 与 `status/stop --all` 的语义。

### 实施顺序

| 顺序 | 从现有代码入手 | 调整后应达到的效果 |
| --- | --- | --- |
| P0 · 1 | `cli.ts`、`commands.ts`、`workspace.ts` | 先按命令分发，再解析项目。以 `refs` 为例串通独立参数、处理器、结构化结果和 CLI 渲染，再迁移其余命令。去掉用默认分支处理未知命令的逻辑。 |
| P0 · 2 | `daemon.ts`、`workspace.ts`、`projects.ts` | 把可复用的工作空间、单次请求上下文和 Code 的语言会话池分开。让 Code 按需发现语言项目。通用工作空间无需导入 JVM 解析器、枚举源文件或启动 LSP。 |
| P0 · 3 | `daemon.ts`、`session.ts` | 将全局串行队列收窄到有状态的单个资源。共享同一服务的启动过程并保持文档更新有序。让独立服务并发，状态和停止请求不会被无关查询阻塞。按活动资源回收会话。 |
| P0 · 4 | `symbols.ts`、`provider.ts`、`providers/` | 将 JVM 签名、重载和字段索引移到对应适配器。分别判断定义、引用、大纲和调用层级能力。选定主服务和补充服务，保留结果来源并隔离解析缓存。 |
| P1 · 5 | `projects.ts`、`session.ts` | 将逐请求的全量 `inventory()` 扫描改为工作空间复用清单、增量同步。将源码变更与 `pom.xml`、`build.gradle(.kts)`、`settings.gradle(.kts)` 等导入配置变化分开处理。 |

建议将已有实现逐步归入 `src/cli/`（参数及渲染）、`src/core/`（分发、通信与工作空间）、`src/modules/code/`（LSP、符号、诊断及适配器）。以依赖方向和行为为验收依据，不要求一次搬完所有文件。

### 调整完成的判断标准

- **命令兼容**　下文 8 条命令继续支持原有调用方式。保留可直接复用的相对路径和位置。新增 `--json` 时，标准输出只含一个完整 JSON 结果，多项目也只输出一份。数据、来源、提示和未完成原因可直接读取，文本和 JSON 不分别查询服务。
- **并发隔离**　同一工作树内，Java 冷启动期间，独立的 Kotlin 定位和 `il status` 可以返回。重复请求不会拉起两个相同服务。停止指定服务不会同时停止另一个服务。不同 worktree 不串用文档或索引。
- **能力独立**　只有定义跳转能力的标准服务仍能处理位置形式的 `il def`。缺少大纲时允许只返回声明位置。多服务合并时，一个服务失败不会抹掉其他已确认的结果。
- **状态新鲜度**　重复查同一符号不逐个读取全仓文件状态。外部编辑、新增、删除源文件后能看到变更。依赖配置变化后能刷新或明确提示需要重新导入。
- **交接一致**　保持 CLI 帮助、本文档和 `skills/il/SKILL.md` 与实际命令一致。按项目规则区分已确认和未验证的行为，不把设计示例当作运行结果。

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

## 默认开源引擎的验收依据

先在 macOS 上分别打通 Java 和 Kotlin 的跨模块查询，再核实混合项目的双向导航。默认路径须能在没有安装 IntelliJ Server、没有 JetBrains 授权的环境中独立工作。JetBrains 的验证单独记录，不是首版开源方案的前置条件。

### 准备工作

- 工作目录为 `/Users/yue/Documents/yue/il`。待分析项目优先选择已有的 Java/Kotlin 混合多模块仓库。Maven 项目以聚合 `pom.xml` 所在目录为根，Gradle 项目以 `settings.gradle` 或 `settings.gradle.kts` 所在目录为根。若只有单语言项目，分开记录结果，混合场景标为未验证。
- 阅读目标仓库的 `AGENTS.md` 和 `agent.local-yue.md`（如有），查看 `git status`。保留现有改动，不改业务源码，不运行项目测试。
- 在 Java 和 Kotlin 中各选一个方法，确认已知调用、接口实现和第三方依赖用法，记下相对路径及行号作为比对依据。优先选有同名方法或重载的例子。

### 执行步骤

1. **准备 Java 服务。** 记录 JDT LS 版本、启动它的 JDK 和业务项目的目标 JDK。按所选 JDT LS 版本配置运行环境，保留项目原有语言级别。为工作树分配独立的 JDT LS 数据目录。
2. **准备 Kotlin 服务。** 记录 kotlin-analyzer 版本和项目导入方式。核对 Gradle 或 Maven 模块、源码目录与依赖是否可见。选择一个 Kotlin 顶层函数和一个类方法作为查询目标。
3. **分别建立 LSP 会话。** 以实际项目根目录设置 `rootUri` 和 `workspaceFolders`，完成 `initialize` 和 `initialized`，处理配置请求，分别记录每个服务提供的符号、引用、实现、调用层级及诊断能力。
4. **确认项目可查询。** 用已知的跨模块引用判断索引是否可用。协议握手完成只表示可以通信。分别记录两个服务的就绪时间，再从 Java 和 Kotlin 各选一个跨语言调用点作双向查询。
5. **在同一会话中连续查询。** 通过 `textDocument/didOpen` 打开目标文件。协议坐标从 0 开始，列按协商的字符编码计算。报告中的行列统一从 1 开始。按服务记录进程 PID，确认重复查询复用了对应实例。

### 交付标准

| 验证项 | 操作 | 应交回的证据 |
| --- | --- | --- |
| 默认引擎 | 不配置 JetBrains，分别查询 Java、Kotlin 和混合项目 | 列出实际处理请求的服务。全程无需下载、启动或激活 JetBrains |
| 跨模块引用 | 对接口方法发起 `textDocument/references`，排除声明本身 | 命中已知调用的文件和行号，说明是否混入无关同名方法 |
| 双向跨语言导航 | 从 Java 调用点跳到 Kotlin 声明，再从 Kotlin 调用点跳到 Java 声明，分别反查引用 | 分方向记录调用点、声明及实现位置，区分源码、编译产物和未解析的引用 |
| 接口实现 | 对接口或方法发起 `textDocument/implementation` | 返回已知实现类及位置 |
| 第三方 JAR | 对依赖中的类型发起 `textDocument/definition` | 记录实际返回的 URI 类型、目标类名，并区分能定位和能读取源码或反编译内容 |
| 代码诊断 | 使用服务器支持的拉取或推送诊断 | 给出一条已知错误的位置和消息。项目无现成错误时，可仅在 LSP 内存文档中引入未定义符号，再恢复原文确认诊断消失 |
| 外部文件同步 | 在独立临时工作区中分别修改 `.java` 和 `.kt` 文件，再查询同一符号 | 分别记录新结果何时可见，区分自动感知、客户端重读后发送 `didChange`、必须重启三种情况 |
| 资源与延迟 | 记录首次启动到跨模块查询可用的耗时，再在同一会话重复该查询 | 首次就绪耗时、连续查询耗时、索引稳定后服务进程的常驻内存，注明是否已有索引缓存 |

### 收尾与回报

优先复用现有工具。若确需临时客户端，放在 `/tmp/tools/il-lsp/`，用完仅清理本次创建的临时目录。正常发送 `shutdown` 和 `exit`，只关闭本次启动的服务。不要把服务器发行包、索引、业务源码或原始日志放进 `il`。

交接时记录服务器版本、项目 JDK、项目结构和启动条件。按 Java、Kotlin 和混合项目分别标明通过、失败或未验证，附实际取得的证据。遇到阻塞时写明卡在哪一步，保留原始错误的脱敏摘要。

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

## 参考资料

- [Netflix 的实验与进程复用方案](https://blog.jetbrains.com/ai/2026/10/how-netflix-made-ai-coding-agents-more-efficient/) 说明为何要保持索引可用。其效率数字不作为本机验收门槛。
- [JetBrains 官方 Neovim 客户端](https://github.com/JetBrains/intellij-lsp.nvim) 仅供可选适配器参考，包括 macOS 发行包、项目导入和虚拟源码读取。
- [LSP 规范](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/) 用于核对请求、位置编码与文档同步行为。
