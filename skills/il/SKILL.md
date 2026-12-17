---
name: il
description: 在 Java、Kotlin、Vue、TypeScript、JavaScript、Python、Go、Rust、C、C++、C#、HTML、CSS、JSON、YAML、XML、Bash、SQL、Lua 及 il 已配置语言的项目中定位符号、查引用和实现、分析调用链、阅读源码及检查 Git 变更时优先使用本地 il。通用于 Codex 和 Claude Code。
---

在目标工作树中直接执行需要的查询。il 是原生程序，自动复用当前工作树的 Daemon 和索引。首次使用相关语言时可能安装本机工具和导入构建模型。只在可信项目操作，不自行开启商业引擎、运行项目测试或修改依赖。

| 目标 | 首选命令 |
| --- | --- |
| 只知道关键词 | `il symbol 关键词` |
| 解析调用、导入、模板绑定 | `il def 路径:行:列` |
| 改动前找使用点 | `il refs 符号或位置` |
| 从接口追到实现 | `il impl 符号或位置` |
| 读取一处声明、局部函数或依赖源码 | `il source 符号或位置` |
| 追上下游调用 | `il callers 符号或位置 --depth 2` 或 `il callees 符号或位置` |
| 项目规则允许时检查工作树 | `il check --changed` |

- 已有位置就跳过符号搜索。行列从 1 开始，列按 UTF-16。带空格的路径、JVM 签名、短 URI 要整体引用。PowerShell 和 macOS 用单引号，cmd.exe 用双引号。
- Java、Kotlin 可用 `il refs 'UserService#getUserById(Long)'`。其他语言优先用服务返回的名称或位置。多个候选时从列表选准确声明。文本中的 `il://…` 可直接回传。JSON 中路径相对各自 `results[].root`。
- Vue 模板上先用 def，组件文件的 1:1 可反查导入，脚本导入标识符可反查模板标签。引用与直接调用分开看，反射、代理、框架绑定、生成代码和跨语言调用需要额外核实。
- Monorepo 在子项目目录查名称。需要判断根目录或路由时才用 `il languages`，必要时加 `--server ID`。服务及安装状态用 `il servers`、`il doctor`、`il status --verbose`。无需每次先执行 start、install 或 stop。
- 多服务结果、诊断和自动处理用 `--json`，只读取一次输出，检查 `code`、`status`、`problems`、`notes`、`servers` 和诊断 `summary.unchecked`。0 表示完成，1 表示目标未找到、歧义或有诊断错误，2 表示失败或未完整覆盖。保留 partial 中的成功结果，unsupported、not-ready 和未检查均不能解读成零命中。静态诊断不等于构建或测试。
- 源码改动落盘后再查。文件事件可能延迟，新增文件可通过 languages 核对清单。热查询直接复用服务，版本交接自动进行。发现旧版实例先查 `il status --all --json`，不要代替其他 Agent 关闭服务。仅按用户明确要求执行更新、卸载和全局停止。
