use thiserror::Error;

#[derive(Debug, Error)]
#[error("服务不支持 {0}")]
pub struct Unsupported(pub String);

#[derive(Debug, Error)]
#[error("{0}")]
pub struct NotReady(pub String);

pub const SERVER_EXITED: &str = "服务已退出";
pub const NOT_READY: &str = "索引未就绪，请用 il status 查看状态";
pub const TIMEOUT: &str = "超时，查询未完成";
pub const EXIT_TIMEOUT: &str = "服务退出超时";
pub const MISSING_HEADER: &str = "语言服务响应缺少 Content-Length";
pub const INVALID_FILE: &str = "无法转换文件 URI";
pub const INVALID_COMMAND: &str = "缺少服务启动命令";
pub const NO_CONTENT: &str = "服务没有返回源码";
pub const MISSING_DIAGNOSTICS: &str = "未返回完整诊断";
pub const NO_PUSH: &str = "未收到推送诊断，服务未提供拉取诊断";
pub const JAVA_IMPORT: &str = "Java 工作区导入失败";
pub const GRADLE_IMPORT: &str = "Gradle 工程导入失败";
pub const JAVA_CLASSPATH: &str = "JDT LS 源目录不在构建路径中，请检查项目导入";
pub const KOTLIN_IMPORT: &str = "Kotlin 导入未完成";
pub const IDEA_LICENSE: &str = "JetBrains 服务未授权";
pub const IMPORT_FAILED: &str = "项目导入未完成";
pub const PLUGIN_BLOCKED: &str = "托管 Vue 服务不加载项目配置指定的插件";

pub fn incompatible_jdk(reason: &str, highest: &str) -> String {
    format!(
        "{GRADLE_IMPORT} {reason} 请执行 il stop，再用 IL_JAVA_HOME 指定不高于 {highest} 的 JDK 重试"
    )
}
