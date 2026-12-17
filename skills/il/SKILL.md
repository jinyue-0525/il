---
name: il
description: 在 Java、Kotlin 或配置了 il 的其他项目中定位符号、查引用和实现、追踪调用链、阅读依赖源码或诊断 Git 变更时，优先使用本机 il。适用于 Codex 和 Claude Code。
---

Windows 与 macOS 共用下面的命令。在实际改动所在的 worktree 运行。直接执行目标命令，il 会按需启动服务并复用索引。不要在每次查询前启动或重启服务。

遇到安装、依赖或版本问题时，在任意目录使用 `il --version` 和 `il doctor --json`。更新与卸载会停止共享的 il 会话，只在用户要求时执行 `il update` 或 `il uninstall`。安装说明见 [项目首页](https://github.com/jinyue-0525/il#安装与第一次查询)。

默认用紧凑文本。需要多项目合并、程序读取、按服务核查结果或传递调用树时加 `--json`，一次查询即可。读取 `results[].root`、`status`、`data`、`notes` 和 `problems`。同名候选见 `candidates` 或 `data.definitions`。调用边的 `site` 是调用位置，`node.location` 是声明位置。检查变更时同时读取 `summary.unchecked` 和文件的 `reason`。

| 已知信息或目标 | 最短操作 |
| --- | --- |
| 只有名称 | `il symbol 关键词` |
| 确认调用点绑定的声明 | `il def 路径:行:列` |
| 改动前找使用处 | `il refs '包名.类名#方法名(参数类型)'` |
| 接口的实现 | `il impl '类名#方法名'` |
| 只读目标方法或 JAR 内容 | `il source 路径:行:列` |
| 追溯入口或展开下游 | `il callers '类名#方法名' --depth 2` 或 `il callees 路径:行:列` |
| 项目规则允许检查变更 | `il check --changed` |

- 已有签名或位置时，省去 `symbol`。签名和带有特殊字符的 URI 用单引号。PowerShell 可直接用单引号，cmd.exe 请改用双引号。Windows 支持盘符路径，项目相对路径可跨平台复用。行列从 1 开始，列按 UTF-16 计。直接复用输出中的位置，Kotlin 顶层函数也可用包名加函数名。
- 多个候选时，选准声明位置再查。调用树默认一层，标出的是调用点，遇到接口用 `impl` 选实现。递归标记后该分支结束。普通引用、反射和动态代理都不能直接当作调用边。
- 混合项目留意覆盖提示。Kotlin 调 Java 可以反查，Java 调 Kotlin 可能缺失。需要核对两个方向时分别在调用点查 `def`，报告已确认位置与缺失的方向。区分依赖源码和反编译内容。
- 查无结果、候选不唯一、未就绪和能力不支持要分开处理。退出码 1 也可能表示有诊断错误。退出码 2 时保留成功部分，列出未完成原因。用 `il status` 看进程及能力，必要时用 `il status --all` 区分工作树。多个 Agent 共享服务，避免随意停止其他会话。
- 默认由 JDT LS 处理 Java，kotlin-analyzer 处理 Kotlin。用 `--server jdtls` 或 `--server kotlin-analyzer` 单独核对时，说明覆盖范围。仅在用户已启用后使用其他服务。不要代用户接受协议或激活服务。
- 文件落盘后再查。诊断覆盖已暂存、未暂存、未跟踪的匹配文件，可能包括用户原有改动。分别汇报静态诊断和实际构建结果。优先交接签名、位置和必要片段。
