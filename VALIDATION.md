# 原生版验证记录

2026-12-17 在 Apple Silicon Mac 上对照 [迁移基准 61dd0aa](https://github.com/jinyue-0525/il/commit/61dd0aa) 与 Rust release 构建。仅对现有业务工作区执行查询。编辑、异常退出、故障注入和切换实验均使用隔离配置或公开项目临时目录，没有运行业务项目测试。

## 版本冲突如何复现

旧代码 [5b0e2ec 的地址生成](https://github.com/jinyue-0525/il/blob/5b0e2ec/src/core/workspace.ts) 仅包含项目路径和用户配置。[旧命令表](https://github.com/jinyue-0525/il/blob/5b0e2ec/src/modules/code/contracts.ts) 没有 `languages`。当日 15:56:18 启动的 Node 进程 PID 17610 持有 JDT LS PID 17622。在此期间替换本机编译结果后，新 CLI 的帮助里已有 `languages`，访问旧端点的 `languages` 和 `refs` 均返回“未知命令 languages”。旧服务的 `status` 仍可正常响应。另一组 JDT LS PID 20108 来自独立的验证配置，不能仅凭工作区同名断言发生重复初始化。

[旧版多语言路由](https://github.com/jinyue-0525/il/blob/61dd0aa/src/modules/code/routing.ts) 的一次普通查询先调用识别再分项目发请求，单项目为两次 IPC。新程序在业务请求前核对注册记录，将身份和请求放在一个消息中，在 Daemon 内分组并合并。热调用只有一次业务 IPC。启动、切换和 `--all` 另计。

在公开 Java 样本中单独启动不支持 `languages` 的历史版本，PID 47672。Rust 版能列出旧实例并直接完成 `symbol Person`，没有向旧实例发送不认识的查询。运行结束时旧 JDT LS PID 仍为 47672。

## 客户端与进程

同一台机器、同一份迁移前项目中的 TS 源码与同版本 TypeScript Language Server。每次新建 CLI 进程，外部单调时钟计时，标准输出重定向，首次调用后各采样 25 次，表中单位为毫秒。测量期间机器还在执行其他并行任务。数值是本次样本，不代表所有项目。

| 命令 | 旧 P50 | 旧 P95 | Rust P50 | Rust P95 |
| --- | ---: | ---: | ---: | ---: |
| `--version` | 57.43 | 74.01 | 4.01 | 4.79 |
| `--help` | 50.53 | 58.47 | 3.88 | 5.11 |
| `status` | 47.46 | 62.59 | 4.14 | 5.35 |
| `languages` | 76.54 | 81.19 | 4.74 | 5.75 |
| `symbol FileIndex` | 84.95 | 90.68 | 6.10 | 7.49 |
| `def src/modules/code/files.ts:28:14` | 77.47 | 86.68 | 5.30 | 6.73 |

- 从空会话到首次返回 `languages` 用时 175.9 → 21.62 ms，随后启动已安装的 TS 服务并首次查符号用时 639.81 → 556.29 ms。新下载的未缓存程序首次在 macOS 启动，另一次采样曾用时 370 ms。
- 同一热服务的 20 路客户端共查 60 次符号，吞吐量从 49.5 提升到 577.8 次/秒，请求中位数从 394.01 降到 26.50 ms。原生测试中 PID 54079 的 Daemon 与 TS 服务 54122 被重复使用。另一个 Git worktree 分别使用 54254 与 54266。
- 同一小型 TS 工程一前一后使用两种 IPC，直接从连接计到读取完整回复，各 60 次。`status` 为 0.072 → 0.035 ms，`languages` 为 0.074 → 0.031 ms，`symbol add` 为 0.702 → 0.214 ms。旧数值对应单项请求，业务 CLI 原先还需额外完成识别。控制请求的传输和协商低于 1 ms。符号数据含服务查询、合并与序列化时间。
- 在此小型工作区，常驻 Daemon 空闲 RSS 约 87.8 → 10.9 MiB。`/usr/bin/time -l` 的 CLI 峰值 RSS 约 85.1 → 7.8 MiB。独立的服务进程另计。Rust 可执行文件约 14 MiB，三平台压缩包各约 3.3–3.4 MiB。旧程序由 JS、运行时和原生依赖组成，没有口径相同的单个可执行文件。
- 对照候选时最小 Node 进程启动中位数 27.16 ms，轻量 Go 客户端约 4.18 ms，Rust 约 2.88 ms。最终交付为完整 Rust 程序。常规启动、热 IPC 和热符号查询的中位数达标。5 ms 是启动和额外管理时间的目标，服务端查询本身可明显超过此值。未将不同进程样本之差当作精确的语言服务器内部耗时，也未单独量化每个解析或渲染函数。

## 生命周期与并发

| 场景 | 实际结果 |
| --- | --- |
| 同时首查 | 同一临时 Git 仓库中 20 个客户端混合调用 def、refs、callers、symbol，全部返回 0，用时 365 ms，只有一次 TS 索引启动。另见 [Go 并发数据](RUST-SERVERS.md) |
| 同版本升级 | 同一产品版本的协议 2 → 3，20 个客户端同时切换，全部成功，用时 961 ms。Daemon 51067 → 51175，TS 51098 → 51187，只启动一次新索引。旧版已接收的 Python 引用查询返回成功。之后旧 CLI 返回明确的不兼容提示和退出码 2 |
| 仅渲染变化 | 重编译使 CLI Build ID 从 `e8f731da` 变成 `5410f5dc`，Daemon PID 59189、TS PID 59211 保持不变，`compatible=true` |
| 异常退出 | 终止本次验证创建的临时 Daemon 51175 后，下一次定义查询返回 0。旧端点没有阻止新会话。再次复测时，崩溃的 64231 由 64251 接手，旧 socket 被释放 |
| 空闲回收 | 独立配置设为空闲 1 秒，3 秒后 status 返回空列表 |
| 多语言和故障 | 首次查 TS 文件只启动 TS，查 Python 后再启动 Pyright。将 Pyright 指定到不存在的路径时保留 TS 的声明及独立错误，退出 2。Vue 协同中的单服务失败见 [Web 实测](WEB.md) |
| Git 诊断 | 临时仓库含已暂存、未暂存和未跟踪文件。JSON、JSONC、TS、Python 共检查 7 个路径，未检查 0，报告 1 个问题。另验证了 Vue 双服务按路径去重 |
| 外部修改 | TS 同一 PID 53871，连续五轮创建、原子替换、删除后立即以名称查询，分别命中新声明、更新后的声明和无匹配 |
| Cargo Workspace | il 自身的 4 个 crate 共 34 个 Rust 文件。调整前创建 4 个 rust-analyzer，冷查 6.578 s。调整后共用 PID 62527，冷查 2.961 s，热查约 7 ms，重复声明已消除 |
| 首次自动安装 | 在独立 HOME、PATH 只有系统目录的环境中，初始 servers 列表为空。首次 Python refs 自动获取 Node 和 Pyright，11.270 s 找到调用，第二次同一工作树约 6 ms。禁用自动安装后，缺失的 TS 服务明确报错且退出 2 |
| 离线复用 | 已安装的服务使用离线 npm 配置、不可达的 HTTP/HTTPS 代理仍完成查询。缓存路径不刷新注册表。没有对每个第三方进程做网络抓包，项目导入仍可能访问上游 |

## Java 和 Kotlin

- Maven 多模块，已有 Maven 本机依赖，离线模式。JDT LS 1.64.0 首次使用新的原生索引，握手与导入等待 14.782 秒，首次 `refs` 端到端 27.291 秒，RSS 约 1.28 GiB。复用同一磁盘目录后就绪 1.643 秒，首次 `refs` 6.320 秒，热 `symbol` P50/P95 37.18/48.12 ms，热 `refs` 193.77/250.52 ms，Daemon 约 23.6 MiB，JDT 约 1.14 GiB。最后一次构建复测就绪 1.777 秒，首次 `refs` 3.998 秒。
- 接口和实现的 `selectUserById` 均为 3 文件 6 处，含控制器第 110 行和另一 Maven 模块第 94 行。调用者、下游调用、实现、名称匹配、重载歧义及未找到返回码 1 已核对。依赖 `ObjectUtil.isNull` 的短位置可直接传给 source，并读取第 203 行的源码。Lombok 作为 JDT 的 Java agent 加载。
- Android Kotlin 工程复用 Gradle 模型。kotlin-analyzer 1.3.0 就绪 332 ms，首次 `refs` 799 ms，热 `symbol` 6.94/7.69 ms，热 `refs` 86.14/102.73 ms。Daemon 约 18.3 MiB，服务约 79.1 MiB。`symbol settle` 只命中两个声明，`Motion#settle` 7 处引用，`PageTurner#settle` 可展开两层。`AppNav.kt:81:9` 定位到局部函数，源码可读。该目标的调用层级返回 unsupported 并带完整标签。
- 业务项目按引擎执行 `check --changed` 时匹配数为 0，错误与警告均为 null。真实变更诊断另在 Windows 的 Gson 和 Spring Petclinic Kotlin 临时检出目录验证。JDT 在导入时刷新了已有的 Eclipse 项目元数据，业务源码未编辑。没有运行业务测试。Java/Kotlin 混合跨语言查询及可选的 JetBrains 引擎本轮未验证。

### 声明变化的连带检查

1,274 个 Java 文件的 Maven 业务项目，在独立克隆中修改并还原，JDT LS 已完成导入。

| 修改 | 受影响文件 | 耗时 |
| --- | ---: | ---: |
| 只改方法体 | 0 | 0.7 s |
| 接口方法加参数 | 4 | 首次 7.6 s，再次 1.9 s |
| VO 字段改名，使用者调用 Lombok 访问器 | 4 | 2.3 s |
| 接口新增抽象方法 | 1 | 0.7 s |
| 公共返回类的静态方法改名 | 105 | 首次 9.4 s，再次 6.6 s |

- 整个项目按名称冷查符号约 230 ms，不启动 JDT。
- JDT LS 1.64.0 处理带范围的整篇替换时，可能留下旧文本的尾部并报告不存在的语法错误，预热后修改文件可复现。改为不带范围的全文变更后，同一流程连续 5 轮正确。
- 变更通知之后立即查引用，JDT 会按旧声明返回空结果。校验变更文档后再查，编辑与查询交替 15 次均正确。
- kotlin-analyzer 1.3.0 能报告参数、返回类型不符和未实现的抽象成员，不报告找不到的函数、类型、成员和导入。

## 安装和平台

- [三平台构建](https://github.com/jinyue-0525/il/actions/runs/50013183287) 在 Apple Silicon、Intel 和 Windows x64 编译并执行原生版本命令，发布步骤均跳过。Apple Silicon 上使用隔离 HOME、含空格路径和不含 Node 或 Cargo 的 PATH 验证安装、双 Skill、更新和卸载。使用三个真实构建生成发行归档、公式和 npm 包，并核对摘要。未在 Intel Mac 或 ARM64 Windows 上做全语言语义验证。
- macOS npm 使用临时前缀安装旧版 0.1.1，再切到本地原生 tgz。可执行文件与构建件一致，`doctor` 报告 npm 通道，两处 Skill 内容一致。更新和卸载的 stdout 都是一个 JSON。
- [Windows x64 运行](https://github.com/jinyue-0525/il/actions/runs/50012329439) 中，Java 与 Kotlin 的 8 条命令、一键安装、升级和卸载通过。多语言作业验证 Vue 组件跳转、组件引用、Python、Go、Rust 符号和其余受管服务安装。早期作业暴露了 npm 卸载重装问题。修复 Skill 目录联接和运行中文件锁后，[独立 Windows 安装作业](https://github.com/jinyue-0525/il/actions/runs/50012329439/job/154166931770) 在不含 Node、Cargo 和 JDK 的 PATH 上完成直装、检查和卸载，再在含空格路径中安装原生 npm 包、检查并卸载，退出码均为 0。未把 macOS 的完整矩阵推算为 Windows 全量实测。

公开预览包的匿名下载曾经成功，后续 nightly.link 返回 HTTP 500。因此预览脚本优先使用已有的 GitHub CLI 登录态，另保留匿名和本地归档通道。使用 GitHub 官方接口获取 darwin-arm64 归档后，实测 SHA-256 与官方摘要一致，在中文、空格用户目录安装成功。移除 PATH 中的开发工具后，`doctor` 和两份 Skill 检查通过，`servers` 初始为空。正式版下载地址保留，本次未发布。

## 设计取材

- [Gradle DaemonCompatibilitySpec](https://github.com/gradle/gradle/blob/master/platforms/core-runtime/daemon-protocol/src/main/java/org/gradle/launcher/daemon/context/DaemonCompatibilitySpec.java) 和 [Bazel 客户端](https://github.com/bazelbuild/bazel/blob/master/src/main/cpp/blaze.cc) 用于研究兼容性判定与启动竞争。il 按工作树和配置加锁且不主动杀掉旧代。
- [Watchman 版本协商](https://github.com/facebook/watchman/blob/main/website/docs/cmd/version.md)、[VS Code 本地 IPC](https://github.com/microsoft/vscode/blob/main/src/vs/base/parts/ipc/node/ipc.net.ts)、[rust-analyzer 调度](https://github.com/rust-lang/rust-analyzer/blob/master/crates/rust-analyzer/src/main_loop.rs) 用于划分静态能力、活动请求与服务生命周期。
- [agent-lsp](https://github.com/blackwell-systems/agent-lsp)、[serena-cli](https://github.com/Be90nia/serena-cli) 和 [lsp-client](https://github.com/johannilsson/lsp-client) 用于核对同根会话共享、启动进度及同版本多次编译的处理。上述项目仅参考设计。安装元数据、适配器和直接依赖见 [来源说明](LANGUAGE-SERVERS.md)。
