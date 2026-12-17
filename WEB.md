# Vue、TypeScript 和 JavaScript 的协同与验证

## 服务如何分工

il CLI 和 Daemon 由 Rust 实现。TypeScript 和 JavaScript 共用 [typescript-language-server](https://github.com/typescript-language-server/typescript-language-server) 6.1.0 及 TypeScript 6.0.3。包含单文件组件的项目再加载 [Vue 官方语言工具](https://github.com/vuejs/language-tools/tree/v3.4.1/packages/language-server) 3.4.1 和同版本的 `@vue/typescript-plugin`。Node.js 仅用于运行这些上游服务。托管进程固定使用 il 安装的 TypeScript SDK，关闭自动类型包下载，不启用 tsserver 的本地插件加载。

Vue 官方工具读取 `vueCompilerOptions.plugins` 时可以执行项目指定的代码。托管服务启动前，il 通过 [Oxc Resolver](https://github.com/oxc-project/oxc-resolver) 解析 tsconfig、jsconfig 及其 `extends` 和 `references`，发现非空的 Vue 插件列表时报告文件路径并拒绝启动。启动检查只覆盖当时可解析的配置，项目依赖、路径别名和类型仍从本机读取。请仅分析可信的项目。

- [Vue 官方混合模式](https://github.com/vuejs/language-tools/wiki/Neovim)中，Vue 服务通过 `tsserver/request` 发送请求。il 借用同一项目的 TS 会话，通过 `workspace/executeCommand` 调用 `typescript.tsserverRequest`，再以相同序号发送 `tsserver/response`。两端都同步原始 `.vue` 文档，由官方工具映射虚拟代码和实际位置。
- TS 插件处理组件、脚本、模板表达式和调用层级。Vue 服务补充模板与样式导航和诊断。Volar 清空虚拟脚本的大纲时，il 用 Oxc 和 Tree-sitter 定位脚本声明和 CSS 规则的源码范围。多项目仓库中，模块导出在其他项目里的引用由导入图绑定，其余引用、实现和调用边只来自语言服务。
- TS 服务的诊断推送没有文档版本，且会合并通知或省略重复空结果。服务支持 `typescript.tsserverRequest` 时，`check --changed` 直接请求 tsserver 的同步语法、语义和建议诊断。Vue 服务另行拉取诊断，同一份文件按路径计一次。
- 在组件导入标识符上查 `refs` 可看到使用它的模板标签。在跳转得到的 `组件.vue:1:1` 上查 `refs` 通过 tsserver 的 `fileReferences` 查询哪些文件导入这个组件，`source` 可读取整个组件。按事件处理函数名或脚本位置查 `source` 只返回声明所在范围。
- 配置、平台和命令格式见 [README](README.md)。首次出现或移除最后一个 Vue 文件时会重新启动该项目的 TS 服务，匹配插件配置。没有 `tsconfig.json` 或 `jsconfig.json` 的推断项目需要打开清单中的源文件，首次开销与文件数相关。

## macOS 实测

2026-12-17 在 macOS arm64 运行 Rust release 构建。公开项目分别为 [Vue REPL 59212b9](https://github.com/vuejs/repl/tree/59212b9)、[balanced-match 35e45bd](https://github.com/juliangruber/balanced-match/tree/35e45bd)、[p-limit a8a6fbe](https://github.com/sindresorhus/p-limit/tree/a8a6fbe)。下表省略 `il` 和命令名。诊断用临时克隆内的源文件修改验证，业务项目仅查询，未运行项目测试。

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

本机一个 Vben Admin 子应用检测到 152 个 Vue 文件。模板表达式可跳到脚本声明，脚本中调用的 composable 可跳到 TS 文件，从 TS 函数声明反查得到 Vue 中的导入、调用两处，`callers` 只返回调用。另在 Vue REPL 临时克隆中通过 `extends` 引入带注释及尾逗号的 JSONC 配置，其中指定了本地插件。两个托管服务都在启动前拒绝该配置，错误包含实际声明插件的文件路径。

Vue REPL 并发首查 `refs` 与 `def` 各自输出一份 JSON，两次请求共用 TS 进程 51022 和 Vue 进程 51028。临时将 Vue 启动参数改为 `--version` 使其在握手前退出，`def` 仍返回 TS 插件确认的组件位置，同时标记 `partial`、Vue 未就绪和退出码 2。

新增、修改、删除文件在临时 TS 项目中验证。同一 PID 51600 下，`languages` 识别到新增文件后，反查依次得到两处、一处、未找到声明。单用 macOS FSEvents 时曾出现刚创建文件的名称查询未命中。加入 kqueue 后，同一 PID 53871 下连续五轮创建、原子替换和删除后立即查名称均与磁盘一致。监听上限见 [规格](SPEC.md)。

### Python 对照验证

[Click 656c391](https://github.com/pallets/click/tree/656c391) 使用 Pyright 1.1.414。服务动态注册拉取诊断后才进行首次查询。`symbol echo` 返回同名候选。对 `src/click/utils.py:235:5` 查 `refs` 得到 13 个文件的 41 处引用，`callers` 命中 `render_progress` 等调用者。对 `src/click/termui.py:811:15` 查 `def` 和 `source` 都定位到该 `echo` 函数，`impl` 明确报告服务不支持。`callees src/click/termui.py:780:5` 返回 `isinstance`、`style` 和 `echo`。临时去掉第 811 行调用的右括号后，紧接的 `check --changed` 在 130 ms 内返回 3 个错误，首条为 811:16 左括号未闭合。

### 性能采样

空用户目录下，首次 Vue 组件定义查询含两个 npm 包组的安装，共 18.369 秒，随后组件反查 25 ms。根据 npm 日志的起止时间，TS 包组约 4 秒，Vue 包组约 13 秒。下表为引擎已安装后新开会话的单次采样。就绪耗时来自 `status`，首次查询含加载项目和实际分析，热查询为后续 `refs`。RSS 按服务和 tsserver 子进程合计，未计 il Daemon、CLI 和峰值。

| 项目 | 服务 PID · 就绪耗时 | 首次语义查询 | 热 refs | RSS |
| --- | --- | --- | --- | --- |
| Vue REPL | TS 49339 · 58 ms，Vue 49452 · 411 ms | def 2.175 s | 29 ms | 约 763 MiB |
| balanced-match | TS 49522 · 59 ms | symbol 472 ms | 33 ms | 约 294 MiB |
| p-limit | TS 49563 · 54 ms | symbol 410 ms | 66 ms | 约 315 MiB |
| Vben 子应用 | TS 49912 · 52 ms，Vue 49946 · 243 ms | symbol 5.691 s | 126–438 ms | 约 1.69 GiB |
| Click | Pyright 51753 · 354 ms | symbol 912 ms | 17 ms | 约 247 MiB |

### 多应用仓库

2026-12-17 在含 6 个应用和 4,500 余个受跟踪文件的 pnpm 仓库中采样，修改在副本中进行。受影响文件与在主应用执行的 `vue-tsc --noEmit` 对照，新增出错的文件全部包含在内。

| 操作 | 耗时 | 结果 |
| --- | --- | --- |
| 冷 `symbol` 共享包函数 | 88 ms | 未启动语言服务 |
| 首次和热 `refs` 共享包导出 | 1.79 s，57–74 ms | 13 处引用，分布在 4 个应用和测试中，tsserver 约 560 MiB |
| `check`，共享组件的属性类型加必填字段 | 6.9 s | 检查 147 个文件。`vue-tsc` 只查主应用，耗时 10.4 s，新增出错的 50 个文件无遗漏 |
| `check`，共享类的方法改名 | 首次 17.6 s，再次 4.5 s | 检查 115 个文件，对照的 60 个文件无遗漏 |

连带检查需要加载使用者所在应用的类型，上述 `check` 期间 tsserver 约 3.3–4.4 GiB，会话空闲退出后释放。

### 覆盖边界

- Vue 的 `symbol`、`impl` 和调用树依赖 TS 插件。模板绑定可以查引用，不能把事件绑定直接算作调用。Vue REPL 的 `callers src/store.ts:29:17 --depth 2` 能识别组件顶层调用，但组件文件节点不能继续向上展开，结果会标明这一缺口。
- JS 实测了语法错误，类型检查深度由项目的 `checkJs`、文件指令和类型依赖决定。Vue 样式实测了普通 CSS 规则，未覆盖所有预处理器。
- 公开项目的 `impl` 样本是调用点或模板事件到具体函数的跳转。动态加载、运行时注册组件、未安装的依赖和项目自定义编译插件可能影响覆盖范围。服务端未提供调用层级项时保留实际提示。
