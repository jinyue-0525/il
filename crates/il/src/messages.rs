pub const HELP: &str = r#"il symbol <关键词>
il refs | impl | source <符号或位置>
il def <路径:行:列>
il callers | callees <方法或位置> [--depth N]
il check --changed
il languages | servers | doctor
il start | status | stop    (status/stop 支持 --all)
il install <ID> | update [ID] | uninstall [ID]
il registry update
il --version
所有命令支持 --json。代码与服务命令支持 --server ID。位置行列从 1 开始，列按 UTF-16 计。"#;
pub const BAD_POSITION: &str = "需要位置 路径:行:列";
pub const BAD_DEPTH: &str = "深度应为正整数";
pub const NEED_CHANGED: &str = "需要 il check --changed";
pub const NO_PROJECT: &str = "未找到匹配的项目根或语言服务";
pub const NO_FILE: &str = "找不到文件";
pub const DISABLED: &str = "未启用服务";
pub const MISSING: &str = "已查询范围内未找到声明";
pub const AMBIGUOUS: &str = "多个候选，请指定签名或位置";
pub const NO_IMPL: &str = "已查询范围内未找到实现";
pub const NO_CALLS: &str = "已查询范围内未发现直接调用";
pub const NO_RANGE: &str = "内容不可读或无法定位声明范围";
pub const NO_HIERARCHY: &str = "此目标的调用层级";
pub const NO_ENGINE: &str = "此位置没有匹配的语言服务";
pub const UNKNOWN: &str = "未知命令";
pub const NO_SERVICE: &str = "没有匹配的语言项目";
pub const NO_FILES: &str = "没有匹配的变更文件";
pub const COVERAGE: &str =
    "kotlin-analyzer 不收录 Java 文件中的调用，Java → Kotlin 引用和调用链可能缺失";
pub const KOTLIN_NAMES: &str =
    "kotlin-analyzer 不报告无法解析的名称，0 个错误不代表能编译，请以构建结果为准";
pub const JAVA_MIXED: &str = "JDT LS 可能无法解析未编译的 Kotlin 类型，请核对相关 Java 诊断。";
pub const OVERLOAD: &str = "跨语言重载无法唯一确认，已排除相关位置";
pub const TS_SCOPE: &str = "TypeScript 只在声明所属的子项目内查找实现";
pub const UNAVAILABLE: &str = "内容不可读";
pub const BOUNDARY: &str = "依赖边界";
pub const CYCLE: &str = "↩ 回环";
pub const STOPPED: &str = "未启动";
pub const STOPPED_NOW: &str = "已停止";
pub const INSTALLING: &str = "正在安装";
pub const INDEXING: &str = "正在索引";
pub const READY: &str = "就绪";
pub const FAILED: &str = "失败";
pub const RUNNING: &str = "服务运行中，请先停止";
pub const AUTOMATIC: &str = "首次查询时安装";
pub const MANUAL: &str = "未安装，自动安装已关闭";
pub const NOT_MANAGED: &str = "此服务由用户管理";
pub const OCCUPIED: &str = "安装位置已有其他文件，已保留";
pub const NO_CONSENT: &str = "JetBrains 用户协议尚未确认，未启动服务器";
pub const NO_DAEMON: &str = "后台进程启动失败";
pub const TRANSPORT: &str = "通信中断，未重放已发送的查询";
pub const INCOMPATIBLE: &str = "服务版本不兼容，请使用最新安装的 il";
pub const WRONG_WORKSPACE: &str = "工作树或配置不匹配";
pub const DRAINING: &str = "旧版本正在完成已有请求";
pub const NO_HOME: &str = "无法确定用户目录";
pub const NO_JDK: &str = "无法定位 JDK";
pub const UNKNOWN_SOURCE: &str = "缺少可用的安装源";
pub const NOT_GIT: &str = "无法获取 Git 工作树变更";
pub const NO_MARKER: &str = "服务未覆盖此文件";
pub const WAIT_INDEX: &str = "正在等待独占索引";
pub const MISSING_COMMAND: &str = "缺少服务启动命令";
pub const LEGACY: &str = "旧版无协商协议，等待空闲退出";
pub const HELP_REGISTRY: &str = "用法 il registry update";
pub const NOTE: &str = "提示";
pub const INSTALLED: &str = "已安装";
pub const REMOVED: &str = "已卸载";
pub const UPDATED: &str = "已更新";
pub const DOCTOR: &str = "环境检查";
pub const SKIPPED: &str = "未检查";
pub const LOCAL: &str = "本机命令";
pub const REF_NOT_FOUND: &str = "已查询范围内未确认引用";
pub const SOURCE_PROJECT: &str = "项目源码";
pub const SOURCE_DEP: &str = "依赖源码";
pub const SOURCE_DECOMPILED: &str = "反编译";
pub fn count(references: usize, files: u64) -> String {
    format!("{references} 处引用，{files} 个文件")
}
pub fn summary(checked: usize, errors: usize, warnings: usize) -> String {
    format!("{checked} 个文件，{errors} 个错误，{warnings} 个警告")
}
pub fn total(summary: &str) -> String {
    format!("合计 · 已检查 {summary}")
}
pub fn dependents(n: usize) -> String {
    format!("声明变化影响 {n} 个未改动文件，已一并检查")
}
pub fn more(n: usize) -> String {
    format!("另有 {n} 个名称包含此关键字的声明未列出，请输入更完整的名称")
}
pub fn unloaded(files: &[String]) -> String {
    format!(
        "还有 {} 个子项目提到此成员但未加载，引用可能缺失。再次执行会继续加载，涉及 {}",
        files.len(),
        files.join(" ")
    )
}
pub fn uninstalled(files: &[String]) -> String {
    format!(
        "{} 个相关文件所在子项目未安装依赖，无法确认类型。请直接查看 {}",
        files.len(),
        files.join(" ")
    )
}
pub fn unconfirmed(files: &[String]) -> String {
    format!(
        "{} 个文件提到此名称，但有语法错误或使用动态导入，无法确认引用。请直接查看 {}",
        files.len(),
        files.join(" ")
    )
}
pub fn unfinished(n: usize) -> String {
    format!("未完成 {n} 个文件")
}
pub const STARTING: &str = "启动中";
pub const STOPPING: &str = "停止中";
pub const IMPORTING: &str = "正在导入";
