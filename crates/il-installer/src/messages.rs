use std::path::Path;

pub const UNKNOWN: &str = "未列入自动安装清单";
pub const VERSION: &str = "请指定完整的发行版本号";
pub const PINNED: &str = "内置引擎仅支持固定版本";
pub const REGISTRY: &str = "Mason 安装来源或可执行文件已变化，未更新";
pub const DISABLED: &str = "未安装且已禁止自动下载";
pub const CHECKSUM: &str = "发行包完整性校验失败";
pub const MISSING: &str = "发行包缺少可执行文件";
pub const MISSING_HASH: &str = "上游未提供此版本的校验值";
pub const INSTALL_FAILED: &str = "安装失败";
pub const EULA_MISMATCH: &str = "协议摘要不匹配";
pub const CONSENT: &str = "JetBrains 用户协议尚未确认，请运行 il install jetbrains 阅读协议";
pub const IDEA_MANUAL: &str = "JetBrains 需要显式安装和确认协议";
pub const JDK_INVALID: &str = "IL_JDT_JAVA_HOME 必须指向 JDK 25 或更高版本";

pub fn license(launcher: &Path, agreement: &Path, hash: &str, accepted: bool) -> String {
    let status = format!("查看授权 {} license status", launcher.display());
    if accepted {
        status
    } else {
        format!(
            "请阅读 {}\n同意后执行 il install jetbrains --accept-eula {hash}\n{status}",
            agreement.display()
        )
    }
}
