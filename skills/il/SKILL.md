---
name: il
description: 在 Java、Kotlin、Vue、TypeScript、JavaScript、Python、Go、Rust、C、C++、C#、HTML、CSS、JSON、YAML、XML、Bash、SQL、Lua 及 il 已配置语言的项目中定位符号、查引用和实现、分析调用链、阅读源码及检查 Git 变更时优先使用本地 il。通用于 Codex 和 Claude Code。
---

在目标工作树直接查询，Daemon 和索引自动复用，无需先 start。

| 目标 | 命令 |
| --- | --- |
| 只知道关键词 | `il symbol 关键词` |
| 解析调用、导入、模板绑定 | `il def 路径:行:列` |
| 找使用点 | `il refs 符号或位置` |
| 接口到实现 | `il impl 符号或位置` |
| 读声明或依赖源码 | `il source 符号或位置` |
| 调用链 | `il callers 符号或位置 --depth 2`、`il callees 符号或位置` |
| 检查改动及受影响文件 | `il check --changed` |

- 行列从 1 开始。JVM 符号写 `'UserService#getUserById(Long)'`，Lombok 访问器可直接按 `Owner#getName()` 查。输出中的 `il://…` 可直接回传。
- 结果语义：退出码 0 完成，1 未找到、歧义或有诊断错误，2 失败或覆盖不全。unsupported、not-ready、未检查都不等于零命中。`--json` 中路径相对 `results[].root`。
- Vue 模板上先用 def。反射、代理、框架绑定、生成代码和跨语言调用需另行核实。静态诊断不等于构建或测试。
- 不自行开启商业引擎或修改依赖。不要代替其他 Agent 停止服务，仅按用户要求更新、卸载或全局停止。
