# Vue、TypeScript 和 JavaScript 的协同与验证

## 服务如何分工

TypeScript 和 JavaScript 共用 [typescript-language-server](https://github.com/typescript-language-server/typescript-language-server) 6.1.0 及 TypeScript 6.0.3。包含单文件组件的项目再加载 [Vue 官方语言工具](https://github.com/vuejs/language-tools/tree/v3.4.1/packages/language-server) 3.4.1 和同版本的 `@vue/typescript-plugin`。托管进程使用 il 安装的 TypeScript SDK，关闭自动类型包下载，限制从安装目录外加载可执行插件。依赖类型、路径别名和项目配置仍从本地项目读取。

- [Vue 官方混合模式](https://github.com/vuejs/language-tools/wiki/Neovim)中，Vue 服务通过 `tsserver/request` 发送请求。il 借用同一项目的 TS 会话，通过 `workspace/executeCommand` 调用 `typescript.tsserverRequest`，再以相同序号发送 `tsserver/response`。两端都同步原始 `.vue` 文档，由官方工具映射虚拟代码和实际位置。
- TS 插件处理组件、脚本、模板表达式和调用层级。Vue 服务补充模板与样式导航和诊断。Volar 清空虚拟脚本的大纲时，il 用已有的 Tree-sitter 解析器定位脚本声明和 CSS 规则的源码范围。引用、实现和调用边只来自语言服务。
- 在组件导入标识符上查 `refs` 可看到使用它的模板标签。在跳转得到的 `组件.vue:1:1` 上查 `refs` 通过 tsserver 的 `fileReferences` 查询哪些文件导入这个组件，`source` 可读取整个组件。按事件处理函数名或脚本位置查 `source` 只返回声明所在范围。
- 配置、平台和命令格式见 [README](README.md)。首次出现或移除最后一个 Vue 文件时会重新启动该项目的 TS 服务，匹配插件配置。没有 `tsconfig.json` 或 `jsconfig.json` 的推断项目需要打开清单中的源文件，首次开销与文件数相关。

## macOS 实测

2026-12-17 在 macOS arm64、Node.js 26.10.0 运行。公开项目分别为 [Vue REPL 59212b9](https://github.com/vuejs/repl/tree/59212b9)、[balanced-match 35e45bd](https://github.com/juliangruber/balanced-match/tree/35e45bd)、[p-limit a8a6fbe](https://github.com/sindresorhus/p-limit/tree/a8a6fbe)。以下省略 `il` 前缀。诊断用临时克隆内的源文件修改验证，业务项目仅查询，未运行项目测试。

| 命令 | Vue REPL | TypeScript · balanced-match | JavaScript · p-limit |
| --- | --- | --- | --- |
| symbol | `changeViewSize` → `src/SplitPane.vue:54:10` | `maybeMatch` → `src/index.ts:22:7` | `validateConcurrency` → `index.js:144:10` |
| refs | `changeViewSize` → 34:3、46:5。另查 `src/Repl.vue:2:8` → 模板 110:6、124:7 | `maybeMatch` → 6:36、7:36 | `validateConcurrency` → 10:2、95:5 |
| impl | `src/SplitPane.vue:72:18` → 事件处理函数 37:10 | `src/index.ts:6:39` → 22:7 | `index.js:10:5` → 144:10 |
| def | `src/Repl.vue:110:9` → `src/SplitPane.vue:1:1` | `src/index.ts:7:40` → 22:7 | `index.js:10:5` → 144:10 |
| source | `changeViewSize` → 54–59 行，`src/SplitPane.vue:65:15` → 104 行的 CSS 规则 | `maybeMatch` → 22–25 行 | `validateConcurrency` → 144–148 行 |
| check --changed | 把布尔值改为数字，30:3 报 TS2322，Vue 服务也完成检查 | 改变变量的声明类型，45:7 起报 4 个类型错误 | 移除赋值右边的表达式，17:20 报 TS1109 |
| callers | `changeViewSize` ← `dragStart`、`dragMove` | `maybeMatch` ← `balanced` 两处 | `validateConcurrency` ← `pLimit` 和属性 setter |
| callees | `dragStart` → `changeViewSize`，34:3 | `balanced` → `maybeMatch` 两处、`range` 和依赖中的 `slice` | `index.js:133:17` → `pLimit` 134:16、`defineProperty` 137:2 |

Vue REPL 的 `src/Repl.vue:56:19` 可跳到 `src/store.ts:29:17` 的 `useStore`。从后者反查得到三个文件中的五处引用，包括脚本中的导入和调用。TS 的 `src/index.ts:1:64` 可跳到 `src/Repl.vue:1:1`，从该组件反查得到两个 TS 文件中的导入或重导出。`src/SplitPane.vue:37:10` 反查命中模板的 `@mousemove`。

本机一个 Vben Admin 子应用检测到 152 个 Vue 文件。模板表达式可跳到脚本声明，脚本中调用的 composable 可跳到 TS 文件，从 TS 函数声明反查得到 Vue 中的导入、调用两处，`callers` 只返回调用。新增、修改、删除文件另在临时 TS 项目验证，同一 PID 19650 下反查依次得到两处、一处、未找到声明。

Vue REPL 并发首查 `refs` 与 `def` 各自输出一份 JSON，两次请求共用 TS 进程 23023 和 Vue 进程 23022。把 Vue 可执行文件路径临时指向不存在的位置后，`def` 仍返回 TS 插件确认的组件位置，同时标记 `partial`、Vue 启动失败和退出码 2。

### 性能采样

空用户目录下，首次 Vue 组件定义查询含两个 npm 包组的并行安装，共 15.754 秒。根据 npm 日志的起止时间，TS 包组约 5 秒，Vue 包组约 14 秒。下表为引擎已安装后新开会话的单次采样。就绪耗时来自 `status`，首次查询含加载项目和实际分析，热查询为后续 `refs`。RSS 按服务和 tsserver 子进程合计，未计 il Daemon、CLI 和峰值。

| 项目 | 服务 PID · 就绪耗时 | 首次 symbol | 热 refs | RSS |
| --- | --- | --- | --- | --- |
| Vue REPL | TS 19232 · 55 ms，Vue 19265 · 278 ms | 1.079 s | 95–147 ms | 约 675 MiB |
| balanced-match | TS 19650 · 71 ms | 447 ms | 126–131 ms | 约 287 MiB |
| p-limit | TS 19811 · 59 ms | 385 ms | 119 ms | 约 330 MiB |
| Vben 子应用 | TS 20211 · 60 ms，Vue 20466 · 322 ms | 7.946 s | 258–478 ms | 约 1.57 GiB |

### 覆盖边界

- Vue 的 `symbol`、`impl` 和调用树依赖 TS 插件。模板绑定可以查引用，不能把事件绑定直接算作调用。Vue REPL 的 `callers src/store.ts:29:17 --depth 2` 能识别组件顶层调用，但组件文件节点不能继续向上展开，结果会标明这一缺口。
- JS 实测了语法错误，类型检查深度由项目的 `checkJs`、文件指令和类型依赖决定。TS 服务可能只给出变量赋值表达式的范围，例如 `maybeMatch` 的返回内容不含前置 `const`。Vue 样式实测了普通 CSS 规则，未覆盖所有预处理器。
- 公开项目的 `impl` 样本是调用点或模板事件到具体函数的跳转。动态加载、运行时注册组件、未安装的依赖和项目自定义编译插件可能影响覆盖范围。服务端未提供调用层级项时保留实际提示。
