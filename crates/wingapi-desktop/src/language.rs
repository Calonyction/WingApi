//! 只翻译界面文案，项目名称、请求内容和服务器响应保持原文。
use cpui::Locale;
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
}
thread_local! {
    static ACTIVE: Cell<Language> = const {Cell::new(Language::Chinese)};
}
impl Language {
    pub fn current() -> Self {
        ACTIVE.get()
    }
    pub fn activate(self) {
        ACTIVE.set(self);
    }
    pub fn locale(self) -> Locale {
        match self {
            Self::Chinese => Locale::zh_cn(),
            Self::English => Locale::en(),
        }
    }
}
pub fn english() -> bool {
    ACTIVE.get() == Language::English
}
macro_rules! translated {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if crate::language::english() {
            format!($en $(, $arg)*)
        } else {
            format!($zh $(, $arg)*)
        }
    }
}
pub fn tr(label: &str) -> &str {
    if !english() {
        return label;
    }
    english_label(label)
}
pub fn english_label(label: &str) -> &str {
    match label {
        "上一个匹配" => "Previous match",
        "下一个匹配" => "Next match",
        "事件" => "Events",
        "提取为变量" => "Extract variable",
        "添加断言" => "Add assertion",
        "对比" => "Compare",
        "取消固定响应" => "Unpin response",
        "固定响应以便对比" => "Pin response to compare",
        "忽略 timestamp、traceId" => "Ignore timestamp, traceId",
        "正文相同" => "Identical bodies",
        "仅显示前 500 项差异" => "Showing the first 500 changes",
        "允许填写 Git 值（团队共享）" => "Enable Git values (shared with team)",
        "本地值优先，仅保存在本机。密钥请填本地值。" => "Local values take priority. Keep secrets local.",
        "Git 值" => "Git value",
        "保存并发送" => "Save and send",
        "请补齐变量" => "Complete the missing values",
        "变量已停用，请先在环境管理中启用" => "Enable this variable in Environments first",
        "发现服务" => "Discover",
        "选择服务" => "Select service",
        "选择方法" => "Select method",
        "已固定" => "Pinned",
        "固定响应" => "Pinned",
        "本次响应" => "Current",
        "查看正文" => "Body",
        "保存并重新运行" => "Save and rerun",
        "前置脚本已运行。继续将重新执行脚本。" => "Pre-request scripts already ran and will run again.",
        "仅显示最近 200 条事件" => "Showing the latest 200 events",
        "已截断" => "Truncated",
        "复制当前行" => "Copy line",
        "格式化预览过大，已显示原文" => "Formatted preview too large. Showing raw text.",
        "切换环境" => "Switch Environment",
        "搜索环境" => "Search environments",
        "搜索标签" => "Search tabs",
        "没有匹配的标签" => "No matching tabs",
        "没有匹配的环境" => "No matching environments",
        "正在搜索…" => "Searching…",
        "最近项目…" => "Recent Projects…",
        "打开项目…" => "Open Project…",
        "查找当前内容" => "Find in current view",
        "上一个标签" => "Previous tab",
        "下一个标签" => "Next tab",
        "最近使用的标签" => "Recent tabs",
        "反向切换最近标签" => "Cycle recent tabs backwards",
        "Git 提交" => "Git commit",
        "更新项目" => "Update project",
        "查看差异" => "Show diff",
        "打开源文件" => "Open source",
        "回滚选中修改" => "Rollback selected changes",
        "确认回滚" => "Confirm rollback",
        "下一个差异文件" => "Next diff file",
        "上一个差异文件" => "Previous diff file",
        "当前项目中没有对应的接口" => "No matching request in this project",
        "请求编辑区" => "Request editor",
        "变更与日志" => "Changes / Log",
        "变更列表" => "Changes",
        "差异区" => "Diff",
        "变更与差异" => "Changes / Diff",
        "当前区域" => "Current view",
        "全局" => "Global",
        "全部" => "All",
        "常用" => "Common",
        "项目与环境" => "Projects and environments",
        "请求与响应" => "Requests and responses",
        "标签页" => "Tabs",
        "已修改" => "Modified",
        "重复的快捷键" => "Duplicate shortcut",
        "替换绑定" => "Replace binding",
        "已停用" => "Disabled",
        "本地" => "Local",
        "项目设置" => "Project settings",
        "变量名保存在项目中，变量值仅保存在本地" => {
            "Names are saved in the project. Values stay local."
        }
        "凭据请引用本地变量，如 {{token}}" => {
            "Use a local variable for credentials, such as {{token}}"
        }
        "编辑 Git 值" => "Edit Git values",
        "锁定 Git 值" => "Lock Git values",
        "仅名称" => "Name only",
        "仅将名称保存到 Git" => "Save only the name to Git",
        "移除 Git 变量名" => "Remove name from Git",
        "本地值已变化，请重新打开设置" => "Local values changed. Reopen settings.",
        "请先解锁 Git 值" => "Unlock Git values first",
        "在本地停用" => "Disable locally",
        "在本地启用" => "Enable locally",
        "清空本地值" => "Clear local value",
        "删除整行（含 Git）" => "Delete row including Git",
        "保存在项目文件中，可随 Git 提交" => {
            "Saved in project files, available to commit"
        }
        "仅在本地使用，不随项目提交" => "Local only, excluded from project commits",
        "Git 值已被本地值覆盖" => "Local value overrides Git",
        "本地优先，留空使用 Git。勾号表示当前生效的值。" => {
            "Local takes priority. Leave blank to use Git. A check marks the active value."
        }
        "Git 值明文写入项目文件，请勿填写密钥" => {
            "Git values are saved in plain text. Do not enter secrets."
        }
        "停止并关闭" => "Stop and close",
        "运行集合" => "Run collection",
        "Windows 凭据管理器" => "Windows Credential Manager",
        "macOS 钥匙串" => "macOS Keychain",
        "未授权此脚本操作或对应的私密变量" => "Script operation or vault key not authorized",
        "授权键名" => "Allowed keys",
        "如 token，多个键名用空格分隔，留空不授权" => "e.g. token. Separate keys with spaces. Blank denies access.",
        "本次脚本可读取、改写或删除授权的私密变量。" => "Scripts can read, overwrite or delete these secrets during this run.",
        "键名" => "Key",
        "例如 token" => "e.g. token",
        "新值" => "New value",
        "填写实际密钥，如不含 Bearer 的令牌" => "Enter the secret, e.g. a token without Bearer",
        "键名最多 128 字节，不能包含空格、冒号、花括号或控制字符。" => "Use up to 128 bytes without whitespace, colons, braces or control characters.",
        "保存后如何使用" => "Use the saved secret",
        "复制引用" => "Copy reference",
        "1. 复制引用，填入请求头。" => "1. Copy the reference into a request header.",
        "授权使用私密变量" => "Allow access to private variables?",
        "只填写本次允许使用的键名，不要填写密钥值。" => "Enter only the keys you allow for this run. Do not enter secret values.",
        "请求引用" => "Referenced keys",
        "多个键名用空格分隔" => "Separate keys with spaces",
        "私密变量已隐藏。请核对接收密钥的目标地址。" => "Secrets are hidden. Verify the destination before sending.",
        "无法打开 Windows 凭据管理器" => "Cannot open Windows Credential Manager",
        "无法读取 Windows 凭据" => "Cannot read the Windows credential",
        "无法保存 Windows 凭据" => "Cannot save the Windows credential",
        "无法删除 Windows 凭据" => "Cannot delete the Windows credential",
        "Windows 私密变量值不能超过 2560 字节" => "Windows secrets cannot exceed 2560 bytes",
        "无法连接 Secret Service，请检查桌面密钥环和 D-Bus 会话" => "Cannot connect to Secret Service. Check your desktop keyring and D-Bus session.",
        "请先设置默认密钥环" => "Set up a default keyring first",
        "请先解锁默认密钥环" => "Unlock your default keyring first",
        "无法保存到系统密钥环" => "Cannot save to the system keyring",
        "无法查询系统密钥环" => "Cannot query the system keyring",
        "密钥环中存在重复条目" => "Multiple matching keyring items",
        "无法读取系统密钥环" => "Cannot read the system keyring",
        "无法删除密钥环条目" => "Cannot delete the keyring item",
        "Vault 名称或值无效" => "Invalid vault key or value",
        "Vault 值格式错误" => "Invalid vault value format",
        "Vault 读取失败，请检查钥匙串授权" => "Cannot read the secret. Check Keychain permissions.",
        "Vault 写入失败" => "Could not save the secret",
        "Vault 删除失败" => "Could not delete the secret",
        "私密变量" => "Private variables",
        "Cookie" => "Cookies",
        "当前项目" => "Current project",
        "环境" => "Environment",
        "Cookie 环境" => "Cookie environment",
        "Cookie 管理" => "Manage cookies",
        "自动保存并回传同源 Cookie" => "Save and reuse same-origin cookies",
        "开关保存在本机。关闭开关或退出项目会清空 Cookie。手填值优先。" => "Only the setting is saved. Turning it off or closing the project clears cookies. Manual cookies take precedence.",
        "清空 Cookie" => "Clear cookies",
        "离线检查" => "Check offline",
        "脚本依赖" => "Script packages",
        "仅当前环境、本次会话有效。发送时自动获取或刷新 Bearer，显式认证优先。" => "For this environment and session only. Explicit authentication takes precedence over automatic Bearer tokens.",
        "请在浏览器打开链接，授权后粘贴完整回调 URL" => "Open the link in your browser and paste the full callback URL.",
        "客户端凭据" => "Client credentials",
        "授权码 + PKCE" => "Code + PKCE",
        "刷新令牌" => "Refresh token",
        "API 来源" => "API origin",
        "客户端标识" => "Client ID",
        "客户端密钥" => "Client secret",
        "公开客户端可留空" => "Optional for public clients",
        "可选，空格分隔" => "Optional, space-separated",
        "授权地址" => "Authorization URL",
        "回调地址" => "Callback URL",
        "已注册的回调地址" => "Registered callback URL",
        "生成并复制授权链接" => "Copy authorization link",
        "回调结果" => "Redirect URL",
        "粘贴含 code 和 state 的完整 URL" => "Full URL with code and state",
        "启用自动认证" => "Enable automatic authentication",
        "停用并清除令牌" => "Disable and clear token",
        "请填写刷新令牌" => "Enter a refresh token",
        "请重新生成授权链接" => "Regenerate the authorization link",
        "变量来源追踪" => "Variable sources",
        "高亮变量，悬停查看并复制当前值、查看来源和覆盖顺序" => {
            "Highlight variables and hover to inspect or copy values and see overrides"
        }
        "未定义" => "Undefined",
        "已解析" => "Resolved",
        "空值" => "Empty",
        "发送时生成" => "Generated on send",
        "解析失败" => "Resolution failed",
        "内置动态变量" => "Built-in variable",
        "复制变量值" => "Copy variable value",
        "当前作用域中未找到该变量" => "No definition in the current scope",
        "当前生效" => "Active",
        "已被覆盖" => "Overridden",
        "编辑变量" => "Edit variable",
        "选择环境" => "Choose environment",
        "新建变量" => "New variable",
        "本地变量尚不可用" => "Local variables unavailable",
        "（本地）" => " (local)",
        "协议调试" => "Protocols",
        "断开" => "Disconnect",
        "连接地址" => "Endpoint",
        "连接" => "Connect",
        "开始调用" => "Start call",
        "选择 .proto" => "Choose .proto",
        "不选文件时收发 Protobuf 十六进制数据" => "Leave empty for raw Protobuf in hex.",
        "移除" => "Remove",
        "请求类型，如 demo.HelloRequest" => "Request type, e.g. demo.HelloRequest",
        "响应类型，如 demo.HelloReply" => "Response type, e.g. demo.HelloReply",
        "请求类型" => "Request type",
        "JSON 对象，可选" => "Optional JSON object",
        "客户端流式发送（手动结束发送）" => "Client streaming (end manually)",
        "子协议" => "Subprotocol",
        "可选，如 graphql-transport-ws" => "Optional, e.g. graphql-transport-ws",
        "消息记录 · 最近 200 条" => "Messages · Last 200",
        "十六进制，如 0a 02 6f 6b" => "Hex, e.g. 0a 02 6f 6b",
        "输入文本或 JSON" => "Enter text or JSON",
        "待发送消息" => "Message",
        "切换协议或返回时断开连接" => "Switching protocols or leaving disconnects",
        "二进制 HEX" => "Binary HEX",
        "结束发送" => "End stream",
        "发送消息" => "Send message",
        "消息超过 1 MiB" => "Message exceeds 1 MiB",
        "·  正在连接…" => "·  Connecting…",
        "■  已断开" => "■  Disconnected",
        "队列已满或连接已关闭" => "Queue full or connection closed",
        "GraphQL 地址" => "GraphQL endpoint",
        "GraphQL 文档" => "GraphQL document",
        "请填写 GraphQL 文档" => "Enter a GraphQL document",
        "操作名（可选）" => "Operation name (optional)",
        "操作名无效" => "Invalid operation name",
        "JSON 对象" => "JSON object",
        "请求头 JSON" => "Headers JSON",
        "请求头的值必须是字符串" => "Header values must be strings",
        "内省 Schema" => "Introspect",
        "使用当前地址、请求头和认证发送内省查询" => {
            "Request the schema using this endpoint, headers and authentication"
        }
        "导入 JSON" => "Import JSON",
        "导入内省 JSON，或向当前地址请求 Schema。" => {
            "Import introspection JSON or request the schema from this endpoint."
        }
        "缺少 Schema 类型列表" => "Missing schema types",
        "Schema 字段索引超过 32 MiB" => "Schema field index exceeds 32 MiB",
        "Schema 中没有可用字段" => "No fields in this schema",
        "Schema 已加载" => "Schema loaded",
        "搜索字段" => "Search fields",
        "搜索类型或字段，点击补全" => "Search types or fields, click + to complete",
        "没有匹配的字段" => "No matching fields",
        "没有匹配的变量" => "No matching variables",
        "响应" => "Response",
        "复制" => "Copy",
        "正在发送…" => "Sending…",
        "发送请求后查看响应" => "Send a request to see the response",
        "响应已截断，无法判断 GraphQL 结果" => {
            "Response truncated, GraphQL result unknown"
        }
        "GraphQL 响应格式错误" => "Invalid GraphQL response",
        "HTTP 请求失败" => "HTTP request failed",
        "GraphQL 成功" => "GraphQL success",
        "接口文档" => "API docs",
        "文档" => "Docs",
        "生成建议" => "Generate",
        "应用到编辑器" => "Apply to editor",
        "修改要求" => "Instructions",
        "无法连接本机 Ollama" => "Cannot connect to local Ollama",
        "本机模型不可用，请核对模型名" => "Model unavailable. Check the local model name.",
        "本机模型响应格式错误" => "Invalid local model response",
        "文档过长，请使用 CLI 处理" => "Document too long. Use the CLI.",
        "请指定已安装的本地 Ollama 模型" => "Choose an installed local Ollama model",
        "分栏" => "Split",
        "源码" => "Code",
        "文档源码" => "Documentation source",
        "未保存" => "Unsaved",
        "重新生成" => "Regenerate",
        "复制 AI 指令" => "Copy AI prompt",
        "已复制 AI 指令" => "AI prompt copied",
        "复制源码" => "Copy source",
        "从磁盘重新加载" => "Reload from disk",
        "保存文档" => "Save docs",
        "文档已保存" => "Documentation saved",
        "请先保存接口" => "Save the request first",
        "请在所属接口中编辑文档" => "Edit documentation on the parent request",
        "自动生成" => "Generated",
        "文档尚未保存，仍要关闭标签吗？" => "Close this tab with unsaved documentation?",
        "再次点击以替换编辑区内容" => "Click again to replace the editor contents",
        "文档已被修改，请重新读取后合并" => "Documentation changed on disk. Reload and merge your edits.",
        "代码块未闭合" => "Unclosed code block",
        "文档路径不支持符号链接" => "Documentation paths cannot use symlinks",
        "集合" => "Collections",
        "动态组件不能超过 16 个" => "A document can contain up to 16 dynamic components",
        "文档字段过多或路径过长" => "Too many fields or excessively long field paths",
        "文档超过 2 MiB" => "Document exceeds 2 MiB",
        "导出接口文档" => "Export API docs",
        "在线接口文档" => "API documentation",
        "全部集合" => "All collections",
        "本机预览" => "Local preview",
        "在本机浏览器中查看文档，按需加载接口详情，适合大型项目。" => {
            "Preview in your browser. Details load on demand, even in large projects."
        }
        "导出文档" => "Export documentation",
        "静态站点" => "Static site",
        "导出网页和详情文件，部署到静态服务器后按需加载。" => {
            "Host the exported folder on a static server to load details on demand."
        }
        "单文件 HTML" => "Single HTML file",
        "所有详情打包为一个文件，双击即可离线浏览。" => {
            "Open one self-contained file offline in any browser."
        }
        "仅包含已保存的接口，不含参数值、脚本和请求正文。" => {
            "Only saved requests are included. Parameter values, scripts and request bodies are excluded."
        }
        "发布前请检查名称、路径、描述和字段定义。" => {
            "Review names, paths, descriptions and field definitions before publishing."
        }
        "生成本机预览" => "Start local preview",
        "更新本机预览" => "Update local preview",
        "导出站点" => "Export site",
        "导出 HTML" => "Export HTML",
        "复制预览地址" => "Copy preview URL",
        "停止服务并释放缓存" => "Stop preview and clear cache",
        "释放缓存" => "Clear cache",
        "正在检查已保存接口的变更…" => "Checking saved requests for changes…",
        "本机预览已更新" => "Local preview updated",
        "已导出单文件" => "HTML file exported",
        "文档预览已停止" => "Preview stopped",
        "文档生成中断" => "Documentation generation interrupted",
        "接口解析中断" => "Request parsing interrupted",
        "缺少文档快照" => "Missing documentation snapshot",
        "文档缓存不可用" => "Documentation cache unavailable",
        "缺少目录" => "Missing directory",
        "文档模板缺失" => "Missing documentation template",
        "项目配置已变化，请重新生成文档" => "Project settings changed. Generate the docs again.",
        "读取时文件已变化，请重试" => "File changed while reading. Try again.",
        "搜索名称、方法或路径" => "Search by name, method or path",
        "无匹配接口" => "No matches",
        "暂无已保存的接口" => "No saved requests",
        "请求参数" => "Request parameters",
        "位置" => "Location",
        "是" => "Yes",
        "否" => "No",
        "正在加载详情…" => "Loading details…",
        "详情加载失败。请刷新文档，或检查站点的 details 目录。" => {
            "Could not load details. Reload the page or check the site's details folder."
        }
        "证书" => "Certificates",
        "证书管理" => "Certificates",
        "使用自定义证书" => "Use custom certificates",
        "在所有项目中使用已启用的 CA 和客户端证书" => "Use enabled CA and client certificates in all projects",
        "添加证书…" => "Add Certificate…",
        "证书规则" => "Certificate rules",
        "当前环境尚未配置证书" => "No certificates in this environment",
        "证书主机" => "Host",
        "CA 证书" => "CA certificate",
        "客户端证书" => "Client certificate",
        "客户端私钥" => "Client key",
        "证书密码" => "Password",
        "替换整条规则" => "Replace entire rule",
        "导入证书" => "Import certificate",
        "请等待证书读写完成" => "Wait for certificates to finish loading or saving",
        "本机预览和静态站点导出" => "Local preview, static site and HTML export",
        "扩展" => "Extensions",
        "已启用" => "Active",
        "扩展 · 已启用" => "Extensions · Active",
        "管理扩展" => "Manage extensions",
        "返回工作区" => "Back to workspace",
        "导入文件或粘贴" => "Import file or paste",
        "预览请求" => "Preview request",
        "发送请求" => "Send request",
        "请求设置" => "Request settings",
        "响应显示格式" => "Response display format",
        "脚本 · 前置操作" => "Scripts · Pre-request",
        "脚本 · 后置操作" => "Scripts · Post-response",
        "切换侧边栏" => "Toggle sidebar",
        "切换收藏" => "Toggle favorite",
        "切换固定标签" => "Toggle pin tab",
        "Git 预览推送" => "Git preview push",
        "重新打开已关闭标签" => "Reopen closed tab",
        "常规" => "General",
        "快捷键" => "Keyboard shortcuts",
        "搜索操作或快捷键" => "Search actions or shortcuts",
        "未设置" => "Unassigned",
        "按下快捷键…" => "Press keys…",
        "恢复所有快捷键" => "Reset all shortcuts",
        "此组合已保留给系统或文本编辑" => {
            "This shortcut is reserved for the system or text editing"
        }
        "请使用 ⌘、Ctrl 或 Option 加字符，⌘ 或 Ctrl 加回车，或 F1–F12" => {
            "Use ⌘, Ctrl or Option with a character, ⌘ or Ctrl with Enter, or F1–F12"
        }
        "快捷键配置异常，已使用默认值" => {
            "Could not load shortcuts. Using default bindings."
        }
        "按下组合键即可保存，Esc 取消录制" => {
            "Press a shortcut to save it. Esc cancels recording."
        }
        "点击按键修改，所有项目共用" => {
            "Click a shortcut to change it across all projects"
        }
        "关闭标签或差异" => "Close tab or diff",
        "关闭其他标签页" => "Close Other Tabs",
        "关闭左侧标签页" => "Close Tabs to the Left",
        "关闭右侧标签页" => "Close Tabs to the Right",
        "关闭已保存的标签页" => "Close Saved Tabs",
        "关闭所有标签页" => "Close All Tabs",
        "搜索接口（备用）" => "Search requests (alternate)",
        "Git 预览提交" => "Git preview commit",
        "cURL 已解析，尚未发送 · 保存到 Collection" => {
            "cURL parsed, not sent · Save to collection"
        }
        "提交面板" => "Commit panel",
        "保存到 Collection" => "Save to collection",
        "侧边栏" => "Toggle sidebar",
        "关闭差异" => "Close diff",
        "推送…" => "Push…",
        "返回集合" => "Back to Collections",
        "命令面板" => "Command Palette",
        "搜索命令" => "Search commands",
        "没有匹配的命令" => "No matching commands",
        "全部折叠" => "Collapse all",
        "全部展开" => "Expand all",
        "定位当前接口" => "Reveal current request",
        "当前请求尚未保存" => "This request has not been saved yet",
        "自动保存" => "Auto save",
        "停止编辑后自动保存接口、用例和文档" => "Save requests, cases and documents after editing",
        "自动保存失败" => "Auto save failed",
        "保存任务中断" => "Save task interrupted",
        "请检查 JSON 正文" => "Check the JSON body",
        "自动保存失败，仍要关闭标签吗？" => {
            "Auto-save failed. Close the tab anyway?"
        }
        "不保存并关闭" => "Close without saving",
        "已自动保存" => "Auto-saved",
        "正在保存接口" => "Saving request",
        "新建或导入" => "New or import",
        "脚本" => "Scripts",
        "搜索设置" => "Search Settings",
        "清除搜索" => "Clear search",
        "默认请求超时" => "Default request timeout",
        "永不超时" => "Never time out",
        "仅用于新建的 HTTP 请求，0 表示永不超时" => "New HTTP requests only. Set to 0 for no timeout.",
        "超时（毫秒，0 表示永不超时）" => "Timeout (ms, 0 for no timeout)",
        "字体" => "Fonts",
        "字号" => "Font size",
        "界面字体" => "Interface font",
        "界面字号" => "Interface font size",
        "编辑器字体" => "Editor font",
        "编辑器字号" => "Editor font size",
        "系统默认" => "System default",
        "系统等宽字体" => "System monospace",
        "请求体、响应正文和脚本" => "Request bodies, responses and scripts",
        "字体将在重启 WingApi 后应用，字号已即时生效" => "Restart WingApi to apply the font. Size changes take effect immediately.",
        "请求与用例" => "Requests and test cases",
        "界面" => "Interface",
        "主题" => "Theme",
        "外观模式" => "Appearance",
        "版本" => "Version",
        "关于" => "About",
        "启动时自动检查更新" => "Automatically check for updates on startup",
        "检查更新" => "Check for updates",
        "正在检查更新…" => "Checking for updates…",
        "已是最新版本" => "Up to date",
        "下载更新" => "Download update",
        "正在下载并校验更新…" => "Downloading and verifying update…",
        "安装并重启" => "Install and restart",
        "稍后提醒" => "Later",
        "更新已就绪" => "Update ready",
        "更新失败，请在应用设置的关于页面重试" => "Update failed. Retry in Settings → About.",
        "请先保存更改并结束运行中的任务，再到关于页面安装更新" => "Save changes and finish active tasks, then install from About.",
        "请先将 WingApi 安装到可写目录" => "Install WingApi in a writable folder first.",
        "找不到匹配的正式版安装包" => "No matching stable release package found.",
        "安装 deb 更新需要 pkexec" => "Installing a deb update requires pkexec.",
        "安装包校验失败" => "Package checksum mismatch.",
        "本机数据" => "Local data",
        "设置目录" => "Settings directory",
        "项目目录" => "Project directory",
        "没有匹配的设置" => "No matching settings",
        "恢复扩展默认值" => "Reset extensions",
        "代理" => "Proxy",
        "系统代理" => "System proxy",
        "自定义代理" => "Custom proxy",
        "绕过代理" => "Proxy bypass",
        "代理认证" => "Proxy authentication",
        "直连" => "Direct",
        "全局默认" => "Global default",
        "当前环境" => "Current environment",
        "适用范围" => "Scope",
        "代理设置" => "Proxy settings",
        "环境规则仅对当前项目生效" => "Environment overrides apply only to this project",
        "代理范围" => "Proxy scope",
        "继承全局设置" => "Use global settings",
        "发送 HTTP 请求" => "HTTP requests",
        "代理模式" => "Proxy mode",
        "请求协议" => "Use proxy for",
        "代理服务器" => "Proxy server",
        "用逗号分隔域名、IP 或 CIDR" => "Comma-separated hosts, IPs or CIDRs",
        "密码仅在当前会话有效，不写入磁盘" => "Password stays in memory for this session only",
        "代理用户名" => "Proxy username",
        "代理密码" => "Proxy password",
        "密码" => "Password",
        "优先读取代理环境变量，其余使用 macOS 或 Windows 系统 HTTP 代理。" => "Use proxy environment variables first, then the macOS or Windows HTTP proxy settings.",
        "请求直接连接目标服务，不读取系统代理和代理环境变量。" => "Connect directly without using a system proxy or proxy environment variables.",
        "保存在本机，下一次请求生效" => "Saved locally. Applies to the next request.",
        "撤销更改" => "Revert changes",
        "应用代理" => "Apply proxy",
        "请填写代理用户名和密码，用户名不能包含冒号" => "Enter a username without colons and a password.",
        "请至少选择一种请求协议" => "Select at least one protocol.",
        "请输入 HTTP 或 HTTPS 代理地址，不含账号、路径和参数" => "Enter an HTTP or HTTPS proxy URL without credentials, path or query.",
        "绕过列表请填写域名、IP 或 CIDR，不含协议和端口" => "Enter hosts, IPs or CIDRs without a protocol or port.",
        "请在应用设置中重新输入代理密码" => "Re-enter the proxy password in Settings.",
        "应用设置" => "Settings",
        "外观" => "Appearance",
        "跟随系统" => "System",
        "浅色" => "Light",
        "深色" => "Dark",
        "主题色" => "Accent color",
        "深橙红" => "Deep orange-red",
        "灰蓝" => "Slate",
        "青色" => "Cyan",
        "绿色" => "Green",
        "蓝色" => "Blue",
        "紫色" => "Violet",
        "玫红" => "Rose",
        "语言" => "Language",
        "切换为上下分屏" => "Stack request and response",
        "切换为左右分屏" => "Place request and response side by side",
        "恢复默认" => "Reset to defaults",
        "完成" => "Done",
        "设置保存失败" => "Could not save settings",
        "项目读取任务中断" => "Project loading interrupted",
        "磁盘项目暂时不可用，已保留编辑内容。解决冲突后重新加载。" => {
            "Project files unavailable. Your edits are safe. Resolve conflicts and reload."
        }
        "请等待后台操作完成" => "Wait for background tasks to finish",
        "本地工作区" => "Local workspace",
        "已重新加载磁盘变更" => "Reloaded changes from disk",
        "请核对接口、用例与未导入字段。确认前不会写入项目。" => {
            "Review requests, test cases and skipped fields. Changes are saved only after confirmation."
        }
        "导入预览中断" => "Import preview interrupted",
        "目录可用 / 分层。常见凭据保存成变量，文件路径不会保存。" => {
            "Use / for subfolders. Common credentials become variables. File paths are omitted."
        }
        "data 为数据行，runtime 为运行变量。仅当前会话使用，运行变量优先。" => {
            "Set data for the data row and runtime for overrides. Both last for this session."
        }
        "仅本次会话使用。请按 JSON 填写，例如 {\"TOKEN\":\"值\"}。" => {
            "Enter JSON for this session, e.g. {\"TOKEN\":\"value\"}."
        }
        "环境示例  \"environments\": {\"开发\": {\"baseUrl\": \"http://localhost:8080\"}}" => {
            "Example  \"environments\": {\"Dev\": {\"baseUrl\": \"http://localhost:8080\"}}"
        }
        "接口描述、负责人、状态、标签和响应示例。应用后请保存。" => {
            "Description, owner, status, tags and examples. Save the request after applying."
        }
        "当前项目 · 默认只读，写入和发送需单独授权" => {
            "Read-only by default. Editing and sending require separate permissions."
        }
        "找不到 CLI，请先构建 wingapi-cli 或使用完整应用包" => {
            "CLI unavailable. Build wingapi-cli or use the full app bundle."
        }
        "选择文件或粘贴 Postman、Apifox、OpenAPI、Swagger、cURL。不会执行脚本。" => {
            "Choose a file or paste Postman, Apifox, OpenAPI, Swagger or cURL. Scripts will not run."
        }
        "选择存放 wingapi.yaml 的文件夹。已有项目请用「打开项目」。" => {
            "Choose a folder for wingapi.yaml. Use Open project folder for existing projects."
        }
        "脚本对集合内所有请求生效。敏感值请引用个人变量。" => {
            "Scripts apply to all requests here. Use personal variables for secrets."
        }
        "请检查脚本格式" => "Check the script format",
        "请等待本机变量读写完成" => "Wait for local variable storage to finish",
        "请先完成 Git 操作" => "Complete the Git operation first",
        "请等待导入完成" => "Wait for import to finish",
        "请先保存或关闭草稿并结束发送" => {
            "Save or close drafts and finish running requests first"
        }
        "导入" => "Import",
        "新建 Collection" => "New collection",
        "保存请求" => "Save request",
        "项目与环境设置" => "Project and environment settings",
        "AI 接入" => "AI setup",
        "命令行" => "Command line",
        "官方 Skill · 当前用户" => "Official skill · Current user",
        "通过 CLI 测试接口，无需配置 MCP。" => "Test APIs via the CLI. MCP is optional.",
        "安装到 Codex" => "Install in Codex",
        "安装到 Claude Code" => "Install in Claude Code",
        "使用示例" => "Example prompt",
        "新建对话，粘贴示例，让 AI 预览当前项目的测试用例。" => "Paste the prompt in a new chat to preview this project's test cases.",
        "复制示例" => "Copy prompt",
        "已复制示例，包含本机 CLI 和项目路径。" => "Copied the prompt with local CLI and project paths.",
        "安装 CLI" => "Install CLI",
        "正在安装 CLI…" => "Installing CLI…",
        "安装中断" => "Installation interrupted",
        "重新检测" => "Check again",
        "复制命令" => "Copy command",
        "CLI 没有执行权限" => "The CLI is not executable",
        "将 WingApi 所在目录加入用户 PATH" => "Add the WingApi folder to your user PATH",
        "无法更新用户 PATH" => "Could not update your user PATH",
        "请先将 ~/.local/bin 加入终端 PATH，再重试" => "Add ~/.local/bin to your shell PATH and retry",
        "创建命令链接 ~/.local/bin/wingapi" => "Create a command link at ~/.local/bin/wingapi",
        "MCP · 当前项目" => "MCP · Current project",
        "安装 MCP 到 Codex" => "Install MCP in Codex",
        "自动安装需要 Codex CLI。其他客户端请在「手动配置」中复制 MCP 配置。" => {
            "Automatic setup requires Codex CLI. For other clients, copy the MCP config from Manual setup."
        }
        "Codex 接入失败，请检查配置权限" => "Check Codex configuration permissions",
        "MCP 检测失败，请检查项目和 CLI" => "Check the project and WingApi CLI",
        "仅已保存的请求 · 5 分钟内 1 次 · 禁止脚本和上传" => {
            "Saved request only · Once in 5 min · No scripts or uploads"
        }
        "允许编辑" => "Edit",
        "共享值随 Git 同步。本地值请在环境管理中设置。" => {
            "Shared values sync with Git. Set local values in Environments."
        }
        "删除断言" => "Remove assertion",
        "删除标签" => "Remove tag",
        "变量名不能为空或重复" => "Variable names must be unique and nonempty",
        "只读" => "Read only",
        "可搜索、查看和预览，不能写入或发送请求" => {
            "Search and preview only. No writes or requests."
        }
        "可预览、写入和撤销项目变更，不允许删除或发送" => {
            "Preview, apply and undo edits. No deletes or requests."
        }
        "同名配置已存在，未覆盖" => "An existing configuration has been left unchanged",
        "已恢复只读" => "Read-only access restored",
        "应用授权" => "Apply access",
        "手动配置" => "Manual setup",
        "授权已更新，请同步到 Codex 或复制新配置" => {
            "Access updated. Connect Codex or copy the new configuration."
        }
        "接入 Codex" => "Connect Codex",
        "描述" => "Description",
        "撤销授权" => "Revoke",
        "数据行" => "Data row",
        "无法读取 Codex 配置，请检查 Codex CLI" => {
            "Check the Codex CLI and configuration"
        }
        "本地值" => "Local value",
        "本机 MCP 正常 · Codex 尚未应用此配置" => {
            "MCP ready · Configuration pending in Codex"
        }
        "检测连接" => "Test connection",
        "正在检测本机 MCP 和 Codex…" => "Checking MCP and Codex…",
        "测试环境执行" => "Test run",
        "添加标签" => "Add tag",
        "添加路径参数" => "Add path parameter",
        "状态" => "Status",
        "用例断言" => "Case assertions",
        "确认这是测试环境" => "I confirm this is a test environment",
        "示例和模型可在高级 JSON 中编辑" => {
            "Edit examples and schemas in Advanced JSON"
        }
        "请检查变量格式" => "Check the variable format",
        "请检查接口信息格式" => "Check the API metadata format",
        "请检查断言值的类型" => "Check the assertion value type",
        "请检查认证格式" => "Check the authorization format",
        "请确认测试环境和目标地址" => "Confirm the test environment and destination",
        "请选择测试环境" => "Choose a test environment",
        "负责人" => "Owner",
        "运行变量" => "Runtime variables",
        "返回后置操作" => "Back to post-response actions",
        "项目或授权已变化，请重新检测" => {
            "Project or access changed. Test the connection again."
        }
        "高级 JSON" => "Advanced JSON",
        "高级作用域" => "Advanced scopes",
        "请先保存接口并选择测试环境" => {
            "Save the request and select a test environment"
        }
        "请在测试环境中设置共享服务地址" => {
            "Set a shared base URL in this environment"
        }
        "授权已改变，请重新打开 AI 接入" => "Access changed. Reopen AI setup.",
        "AI 授权必须保存在项目外" => "Keep AI access settings outside the project",
        "确认发送" => "Confirm send",
        "另存为用例" => "Save as test case",
        "集合设置" => "Collection settings",
        "目录设置" => "Folder settings",
        "目录已更新" => "Folder updated",
        "个人变量" => "Personal variables",
        "数据行与运行变量" => "Data and runtime variables",
        "新建项目" => "New project",
        "接口信息与示例" => "Request details and examples",
        "正在解析文件，项目尚未修改…" => "Parsing file. No changes yet…",
        "取消" => "Cancel",
        "复制 CLI 命令" => "Copy CLI command",
        "复制 Codex 命令" => "Copy Codex command",
        "复制 MCP 配置" => "Copy MCP config",
        "关闭" => "Close",
        "名称" => "Name",
        "选择 Collection" => "Select collection",
        "目录，如 会员/查询（可选）" => "Folder, e.g. Users/Search (optional)",
        "目录" => "Folder",
        "所属接口" => "Request",
        "用例名称" => "Test case name",
        "保存方式" => "Save as",
        "独立快照" => "Snapshot",
        "关联接口" => "Linked case",
        "跟随已保存的接口，仅覆盖 Query 参数" => {
            "Follow the saved request and override only query parameters"
        }
        "保留当前请求，不随接口修改" => {
            "Keep the current request independent of future changes"
        }
        "服务地址，例如 https://api.example.com（可选）" => {
            "Base URL, e.g. https://api.example.com (optional)"
        }
        "服务地址" => "Base URL",
        "包含环境和前后置操作（脚本原文随项目保存，默认停用）" => {
            "Include environments and steps. Scripts are saved and disabled."
        }
        "选择文件…" => "Choose file…",
        "从剪贴板粘贴" => "Paste from clipboard",
        "选择项目文件夹…" => "Choose project folder…",
        "内容" => "Content",
        "删除空集合" => "Delete empty collection",
        "确认导入" => "Confirm import",
        "打开为草稿" => "Open as draft",
        "预览导入" => "Preview import",
        "确认保存" => "Save request",
        "创建" => "Create",
        "应用" => "Apply",
        "请填写名称" => "Enter a name",
        "请重新发送" => "Send again",
        "标签已改变，请重新发送" => "Tab changed. Send again.",
        "核对以下内容后确认导入。敏感值会转换为变量。" => {
            "Review the preview before importing. Sensitive values become variables."
        }
        "请选择文件夹" => "Select a folder",
        "找不到 Collection" => "Collection not found",
        "Collection 已更新" => "Collection updated",
        "数据行和运行变量仅保存在当前会话" => {
            "Data and runtime variables saved for this session"
        }
        "个人变量仅保存在当前会话" => "Personal variables saved for this session",
        "绑定用例只能覆盖 Query，其他修改请另存为快照" => {
            "Linked cases can override only the query. Save other changes as a snapshot."
        }
        "已保存到本地 · 常见凭据仅在当前草稿保留" => {
            "Saved locally. Common credentials remain in this draft only."
        }
        "更多" => "More",
        "文本" => "Text",
        "文本 · string" => "Text · string",
        "整数" => "Integer",
        "整数 · integer" => "Integer · integer",
        "数字" => "Number",
        "数字 · number" => "Number · number",
        "布尔" => "Boolean",
        "布尔 · boolean" => "Boolean · boolean",
        "数组" => "Array",
        "数组 · array" => "Array · array",
        "对象" => "Object",
        "对象 · object" => "Object · object",
        "文件" => "File",
        "文件 · file" => "File · file",
        "添加" => "Add",
        "参数名" => "Name",
        "类型" => "Type",
        "参数值" => "Value",
        "必填" => "Required",
        "名称 *" => "Name *",
        "选择文件" => "Choose file",
        "支持多选，同名文件分行上传" => {
            "Select multiple files to upload them under the same name"
        }
        "文件需要切换到 form-data" => "Switch to form-data to upload files",
        "值" => "Value",
        "删除" => "Delete",
        "参数" => "Params",
        "请求头" => "Headers",
        "正文" => "Body",
        "前置操作" => "Pre-request",
        "后置操作" => "Post-response",
        "认证" => "Auth",
        "路径参数" => "Path params",
        "断言" => "Assertions",
        "设置" => "Settings",
        "预览" => "Preview",
        "前置操作仅在明确运行后计算，本次不发送。" => {
            "Run pre-request steps to preview without sending."
        }
        "运行前置并预览" => "Run steps and preview",
        "Query 参数" => "Query params",
        "自动" => "Auto",
        "二进制文件" => "Binary",
        "格式化" => "Pretty",
        "表单 · 支持文件" => "Form with files",
        "表单" => "Form",
        "选择上传文件…" => "Choose file…",
        "请求正文" => "Request body",
        "输入请求正文" => "Enter request body",
        "继承 Collection 或目录" => "Inherit from collection or folder",
        "无认证" => "No auth",
        "认证名称" => "Auth name",
        "用户名" => "Username",
        "密码、令牌或 {{变量}}" => "Password, token or {{variable}}",
        "认证值" => "Auth value",
        "个人变量仅保留在本次会话中" => {
            "Personal variables last for this session only"
        }
        "路径参数  /users/{id}" => "Path params  /users/{id}",
        "路径参数名" => "Path parameter name",
        "路径参数值" => "Path parameter value",
        "删除参数" => "Delete parameter",
        "断言  ·  JSON 数组" => "Assertions · JSON array",
        "+ 状态 200" => "+ Status 200",
        "自定义 HTTP 方法" => "Custom HTTP method",
        "自定义方法" => "Custom method",
        "超时（毫秒）" => "Timeout (ms)",
        "超时" => "Timeout",
        "跟随同源重定向" => "Follow same-origin redirects",
        "原文" => "Raw",
        "树" => "Tree",
        "响应头" => "Headers",
        "详情" => "Details",
        "耗时" => "Timing",
        "重定向" => "Redirects",
        "请求准备" => "Preparation",
        "DNS 解析" => "DNS lookup",
        "建立连接" => "Connect",
        "已复用" => "Reused",
        "发送与等待" => "Send & wait",
        "接收正文" => "Download",
        "控制台" => "Console",
        "控制台日志已截断" => "Console output truncated",
        "复制控制台内容" => "Copy console output",
        "清空控制台" => "Clear console",
        "脚本视图" => "Script view",
        "Apifox 导入" => "Apifox import",
        "当前导入选项不支持 Apifox 格式" => {
            "Apifox is not enabled for this import"
        }
        "Postman 导入" => "Postman import",
        "信任来源，启用原集合中已开启的脚本" => {
            "Trust source and enable scripts active in the original collection"
        }
        "变量存储方式" => "Variable storage",
        "项目本地值" => "Project local",
        "项目共享值" => "Project shared",
        "系统钥匙串" => "Keychain",
        "仅保留变量模板" => "Template only",
        "本地存储" => "Storage",
        "明文写入 wingapi.yaml，可随 Git 提交。请勿共享真实密钥。" => {
            "Plain text in wingapi.yaml. Can be committed to Git. Avoid sharing real keys."
        }
        "明文写入项目的 .wingapi-local 目录，Git 默认忽略。强制添加或复制项目时仍可能泄露。" => {
            "Plain text in .wingapi-local. Git ignores it by default. Copies and forced adds may expose it."
        }
        "保存在本机系统钥匙串，不写入项目，不随 Git 提交。" => {
            "Stored in the system Keychain, outside the project and Git."
        }
        "覆盖共享值。项目本地文件默认由 Git 忽略，系统钥匙串不写入项目。" => {
            "Overrides shared values. Project files are Git-ignored by default. Keychain values stay outside the project."
        }
        "共享值  !" => "Shared  !",
        "本地值  !" => "Local  !",
        "共享值可随 Git 提交。本地值优先，清空后使用共享值。" => {
            "Shared values can be committed to Git. Clear a local override to use the shared value."
        }
        "本地值优先，项目本地文件默认忽略" => {
            "Local overrides take priority. Local files are ignored by default."
        }
        "当前导入选项不支持 Postman 格式" => {
            "Postman is not enabled for this import"
        }
        "发送后在这里查看脚本日志和操作结果" => "Send a request to view script logs and step results",
        "正在等待响应…" => "Waiting for a response…",
        "粘贴 cURL" => "Paste cURL",
        "导入 Collection" => "Import collection",
        "接收中" => "Receiving",
        "存示例" => "Save example",
        "抓包指南" => "Capture guide",
        "底部分屏" => "Bottom panel",
        "返回记录" => "Back to traffic",
        "等待请求" => "Waiting for requests",
        "筛选与对比" => "Filter and compare",
        "关闭抓包标签" => "Close capture tab",
        "展开抓包" => "Open capture tab",
        "收起分屏" => "Collapse panel",
        "打开抓包" => "Open capture",
        "重置筛选" => "Reset filter",
        "来源" => "Source",
        "本机" => "Local",
        "方法" => "Method",
        "路径" => "Path",
        "手机 Wi-Fi IP" => "Phone Wi-Fi IP",
        "请填写手机的 Wi-Fi IPv4" => "Enter the phone’s Wi-Fi IPv4 address",
        "正向代理 · HTTP 可查看消息，HTTPS 仅显示隧道连接。" => "Forward proxy · HTTP shows messages, HTTPS shows tunnel connections only.",
        "仅放行指定服务，其他请求会被拒绝。结束前请先恢复原代理。" => "Only the selected origin is allowed. Restore proxy settings before stopping.",
        "桌面代理" => "Desktop proxy",
        "同一连接" => "This stream",
        "SSE · 事件" => "SSE · Event",
        "WebSocket · 接收" => "WebSocket · Received",
        "WebSocket · 发送" => "WebSocket · Sent",
        "HTTPS · 加密隧道" => "HTTPS · Encrypted tunnel",
        "仅记录隧道连接状态和建连耗时，未读取加密内容。" => "Only tunnel status and connection time are recorded. Traffic stays encrypted.",
        "二进制、超限或无法按字段脱敏的消息仅记录元数据。" => "Only metadata is kept for binary, oversized or unstructured messages.",
        "请选择 HTTP 请求，流消息和隧道仅供查看" => "Select HTTP requests. Messages and tunnels are read-only.",
        "跟随最新" => "Follow",
        "暂停跟随" => "Pause",
        "全部连接" => "All streams",
        "抓包" => "Capture",
        "记录和对比 HTTP 请求，导入 HAR，转为用例或 Mock" => "Compare HTTP requests, import HAR, create tests or mocks",
        "抓包中" => "Capturing",
        "正在记录 WingApi 请求" => "Recording WingApi requests",
        "本机转发" => "Local relay",
        "浏览器" => "Browser",
        "手机" => "Mobile",
        "导出 HAR" => "Export HAR",
        "已导出 HAR" => "HAR exported",
        "导出筛选结果，分享前请核对业务数据" => "Export filtered records. Check business data before sharing.",
        "导入 HAR" => "Import HAR",
        "开始抓包" => "Start capture",
        "停止抓包" => "Stop capture",
        "粘贴到 DevTools → WingApi" => "Paste in DevTools → WingApi",
        "测试 API 地址" => "Test API URL",
        "上游来源" => "API origin",
        "电脑局域网 IP" => "LAN IP of this PC",
        "导出浏览器扩展" => "Export extension",
        "HTTPS 入口" => "HTTPS listener",
        "服务证书" => "Server certificate",
        "服务私钥" => "Server key",
        "局域网入口为明文，仅限隔离测试网络和虚构数据。" => "Unencrypted LAN. Only use synthetic data on an isolated test network.",
        "筛选域名、路径、方法、状态码" => "Filter host, path, method, status",
        "筛选抓包" => "Filter captures",
        "转为集合" => "Create collection",
        "没有匹配的记录" => "No matching records",
        "返回工作区发送请求，再从底栏查看抓包。" => "Send a request in the workspace, then open Capture from the bottom bar.",
        "开始记录 WingApi 请求，或拖入 HAR 文件。" => "Record WingApi requests or drop a HAR file here.",
        "选择页面的 API 来源，用开发者工具里的 WingApi 面板配对。" => "Choose an API origin, then pair in the DevTools WingApi panel.",
        "指定测试服务来源，再将客户端 API 地址改为抓包地址。" => "Set a test origin, then use the capture URL as your client’s API base.",
        "仅保留本次会话，保存前请检查业务数据。" => "In memory only. Review business data before saving.",
        "设为基准" => "Pin baseline",
        "打开请求" => "Open request",
        "存为用例" => "Save as test",
        "请选择一条记录设为基准，再选择另一条记录。" => "Pin a baseline, then select another record.",
        "正文缺失、超限或无法按字段脱敏，已省略。" => "Body unavailable, too large or unsupported for redaction.",
        "已打开抓包草稿，请核对并补全凭据后发送。" => "Review the captured draft and add credentials before sending.",
        "启动失败" => "Start failed",
        "导入失败" => "Import failed",
        "性能测试" => "Load testing",
        "自动化测试" => "Automated tests",
        "功能测试" => "Functional",
        "阶梯加压" => "Step load",
        "运行配置" => "Run settings",
        "负载配置" => "Load settings",
        "通过条件" => "Thresholds",
        "测试步骤" => "Test steps",
        "预览测试" => "Preview test",
        "开始测试" => "Start test",
        "停止测试" => "Stop test",
        "串行执行" => "Sequential",
        "并行执行" => "Parallel",
        "循环次数" => "Iterations",
        "添加阶段" => "Add stage",
        "阶段统计" => "Stages",
        "成功率" => "Success rate",
        "限速重复请求，统计吞吐量、错误和延迟分位数" => "Run a bounded test and measure throughput, errors and latency percentiles",
        "固定 RPS" => "Fixed RPS",
        "固定并发" => "Fixed concurrency",
        "并发上限" => "Concurrency limit",
        "时长（秒）" => "Duration (s)",
        "预热（秒）" => "Warmup (s)",
        "预览压测" => "Preview load test",
        "停止压测" => "Stop load test",
        "修改参数" => "Edit settings",
        "已核对目标，仅用于已授权的测试环境" => "I have verified this is an authorized test environment",
        "允许重复发送 POST，确认不会产生业务副作用" => "Allow repeated POST requests without business side effects",
        "开始压测" => "Start load test",
        "平均" => "Average",
        "已完成" => "Completed",
        "预热中" => "Warming up",
        "运行中" => "Running",
        "错误" => "Errors",
        "请输入非负整数" => "Enter a nonnegative integer",
        "并发过大" => "Concurrency too high",
        "本地变量尚未就绪" => "Local variables are not ready",
        "本地 Mock" => "Local Mock",
        "接口 Mock" => "Endpoint Mock",
        "Mock 尚未保存，仍要关闭标签吗？" => "Close the tab and discard unsaved Mock changes?",
        "此用例共用原接口的 Mock，请在原接口修改。" => "This case shares its parent’s Mock. Edit the parent request.",
        "Mock 已停止" => "Mock stopped",
        "正在更新 Mock，请稍后发送" => "Updating mocks. Try again shortly.",
        "项目 Mock" => "Project Mock",
        "保存 Mock" => "Save Mock",
        "搜索 Mock" => "Search Mock",
        "搜索接口、路径或方法" => "Search by name, path or method",
        "在环境菜单选择本地 Mock，然后点击发送。" => "Choose Local Mock in the environment menu, then click Send.",
        "打开接口的 Mock 标签，保存第一个响应。" => "Open the Mock tab on a request and save a response.",
        "本地 Mock 已停止，请启动服务或切换环境。" => "Local Mock is stopped. Start it or switch environments.",
        "环境已切换，请重新发送" => "Environment changed. Send again.",
        "请先配置 Mock 响应" => "Set up a mock response first",
        "加载 Mock 失败" => "Failed to load mocks",
        "正在加载…" => "Loading…",
        "未启动" => "Stopped",
        "延迟" => "Delay",
        "停止 Mock 后可修改端口" => "Stop the mock server to change the port",
        "使用请求端口" => "Use request port",
        "当前接口尚未添加到 Mock 服务。" => "This route has not been added to the mock server.",
        "仅本机可访问。启动后不会更改请求地址。" => "Local only. Starting the server leaves the request URL unchanged.",
        "Mock 运行中" => "Mock active",
        "存为 Mock" => "Save as Mock",
        "当前请求已变更，请重新打开 Mock" => "Request changed. Reopen Mock.",
        "无效的状态码" => "Invalid HTTP status",
        "延迟需为 0–60000 毫秒" => "Delay must be 0–60000 ms",
        "已载入响应。保存到请求将替换原 Mock。" => {
            "Response loaded. Saving will replace the existing Mock."
        }
        "已存入请求草稿，请检查正文后保存请求。" => {
            "Added to draft. Review the body before saving the request."
        }
        "请先填写请求地址" => "Enter a request URL first",
        "复制地址" => "Copy URL",
        "已复制 Mock 地址" => "Mock URL copied",
        "停止" => "Stop",
        "已停止本地 Mock" => "Local Mock stopped",
        "仅监听 127.0.0.1，端口填 0 自动分配。" => {
            "Listens on 127.0.0.1 only. Use port 0 for automatic assignment."
        }
        "Mock 状态码" => "Mock status",
        "延迟 ms" => "Delay ms",
        "Mock 延迟" => "Mock delay",
        "端口" => "Port",
        "Mock 端口" => "Mock port",
        "响应类型" => "Response type",
        "Mock 响应正文" => "Mock response body",
        "用虚构数据测试。保存的 Mock 随请求进入 Git。" => {
            "Use sample data. Saved Mocks are tracked with requests in Git."
        }
        "移除 Mock" => "Remove Mock",
        "已从草稿移除，运行中的版本保持不变。" => {
            "Removed from draft. The running version is unchanged."
        }
        "保存到请求" => "Save to request",
        "启动 Mock" => "Start Mock",
        "更新 Mock" => "Update Mock",
        "添加路由" => "Add route",
        "端口需为 0–65535" => "Port must be 0–65535",
        "本地 Mock 已生效，真实环境保持不变。" => {
            "Local Mock is live. The selected environment is unchanged."
        }
        "Mock 方法和路径重复，请移除冲突的规则" => {
            "Duplicate method and path. Remove the conflicting Mock."
        }
        "状态码需为 200–599，延迟 0–60000 毫秒，响应最多 1 MiB" => {
            "Use status 200–599, delay 0–60000 ms and a body up to 1 MiB."
        }
        "请填写以 / 开头且不含查询串的路径" => {
            "Enter a path starting with / and no query string."
        }
        "二进制预览 · 完整内容请用下载" => {
            "Binary preview · Download for the full response"
        }
        "上一段" => "Previous",
        "下一段" => "Next",
        "未找到更多匹配" => "No further match",
        "无法读取缓存，请下载完整文件" => "Cannot read preview. Download the full response.",
        "响应已截断，可下载完整文件" => "Response truncated. Download to save the full body.",
        "已释放后台响应，重新发送可查看" => "Inactive response released. Send again to view.",
        "查找响应内容" => "Find in response",
        "查找响应" => "Find in response",
        "复制当前内容" => "Copy content",
        "已显示 1500 个节点，可折叠或切换到原文" => {
            "1,500 nodes shown. Collapse nodes or switch to Raw."
        }
        "无匹配内容" => "No matches",
        "折叠或展开" => "Collapse or expand",
        "复制 JSON Pointer" => "Copy JSON Pointer",
        "确认" => "Confirm",
        "初始化 Git 仓库" => "Initialize Git repository",
        "克隆仓库" => "Clone repository",
        "分支" => "Branches",
        "搜索或新建分支" => "Search or create a branch",
        "本地分支" => "Local branches",
        "远端分支" => "Remote branches",
        "管理分支…" => "Manage branches…",
        "请先完成首次提交" => "Make your first commit to get started",
        "获取" => "Fetch",
        "储藏" => "Stash",
        "核对 Git 操作" => "Review Git operation",
        "生成提交说明" => "Generate commit message",
        "添加远端" => "Add remote",
        "Git 提示" => "Git",
        "在当前项目创建 main 分支。文件仍留在工作区。" => {
            "Create a main branch in this project. Files remain in your working tree."
        }
        "初始化" => "Initialize",
        "仅连接你信任的仓库，沿用系统 Git 凭据。" => {
            "Connect only to trusted repositories. WingApi uses your system Git credentials."
        }
        "远端 URL 或本地仓库绝对路径" => {
            "Remote URL or absolute path to local repository"
        }
        "新目录的绝对路径" => "Absolute path to new directory",
        "远端名称" => "Remote name",
        "SSH、HTTPS 或本地绝对路径" => "SSH, HTTPS or absolute local path",
        "克隆" => "Clone",
        "输入分支名称" => "Enter a branch name",
        "新分支名" => "New branch name",
        "切换" => "Switch",
        "合并" => "Merge",
        "变基" => "Rebase",
        "删除已合并分支" => "Delete merged branch",
        "创建并切换" => "Create and switch",
        "储藏说明（可选）" => "Stash message (optional)",
        "储藏说明" => "Stash message",
        "恢复" => "Restore",
        "删除储藏" => "Drop stash",
        "储藏当前修改" => "Stash changes",
        "留空生成本地摘要。填写 Ollama 模型名可用 AI 起草。" => {
            "Leave empty for a local summary or enter an Ollama model name for an AI draft."
        }
        "可选 · 已安装的本地模型名称" => "Installed local model (optional)",
        "模型名称" => "Model name",
        "只提供文件类别和数量，结果写入说明框，不自动提交。" => {
            "Only file types and counts are shared. Review the draft before committing."
        }
        "生成草稿" => "Generate draft",
        "确认推送" => "Confirm push",
        "获取并预览" => "Fetch and preview",
        "确认获取" => "Confirm fetch",
        "确认提交" => "Confirm commit",
        "确认合并" => "Confirm merge",
        "确认变基" => "Confirm rebase",
        "确认切换" => "Confirm switch",
        "恢复到工作区" => "Restore to working tree",
        "确认中止" => "Confirm abort",
        "保存并暂存" => "Save and stage",
        "确认删除" => "Confirm delete",
        "确认执行" => "Confirm",
        "请先保存当前冲突解决结果，或还原编辑" => {
            "Save or revert the current conflict resolution first"
        }
        "操作完成" => "Done",
        "Git 任务中断" => "Git task interrupted",
        "Git 冲突恢复" => "Git conflict recovery",
        "选择左侧的冲突文件，完成合并或中止后重新加载项目。" => {
            "Select a conflicted file, complete or abort the merge, then reload."
        }
        "重新加载项目" => "Reload project",
        "请先用 + 暂存文件，并勾选要提交的内容" => {
            "Stage files with + and select what to commit"
        }
        "提交" => "Commit",
        "刷新变更" => "Refresh changes",
        "Git 操作" => "Git actions",
        "分支…" => "Branches…",
        "储藏与恢复…" => "Stash and restore…",
        "添加远端…" => "Add remote…",
        "获取  Fetch…" => "Fetch…",
        "拉取  Pull…" => "Pull…",
        "克隆仓库…" => "Clone repository…",
        "正在读取工作树…" => "Reading working tree…",
        "当前项目未加入 Git" => "No Git repository",
        "在本机管理版本，或克隆现有项目。" => {
            "Start tracking files or clone a project."
        }
        "初始化仓库" => "Initialize repository",
        "拉取" => "Pull",
        "推送" => "Push",
        "中止" => "Abort",
        "继续" => "Continue",
        "工作区没有变更" => "No local changes",
        "查看提交历史" => "View history",
        "使用本机 AI 生成提交说明" => "Draft a commit message with local AI",
        "提交说明" => "Commit message",
        "其他提交方式" => "More commit options",
        "提交并推送…" => "Commit and push…",
        "冲突" => "Conflicts",
        "已暂存" => "Staged",
        "更改" => "Changes",
        "全部取消暂存" => "Unstage all",
        "全部暂存" => "Stage all",
        "文件历史" => "File history",
        "取消暂存" => "Unstage",
        "暂存" => "Stage",
        "暂存区" => "Index",
        "工作区" => "Working tree",
        "当前版本" => "Current",
        "合入版本" => "Incoming",
        "上一次提交" => "Previous commit",
        "此提交" => "This commit",
        "上一处差异" => "Previous difference",
        "下一处差异" => "Next difference",
        "恢复此版本" => "Restore this version",
        "并排差异" => "Side by side",
        "接口变化" => "API changes",
        "解决冲突" => "Resolve conflicts",
        "共同祖先" => "Base",
        "字段" => "Field",
        "未检测到结构变化，原文请查看并排差异。" => {
            "No structural changes. See the side-by-side diff for the source."
        }
        "采用当前" => "Use current",
        "采用对方" => "Use incoming",
        "还原编辑" => "Revert edits",
        "标记已解决" => "Mark resolved",
        "保存空内容会接受文件删除，请核对后确认。" => {
            "Saving empty content accepts the deletion. Review before saving."
        }
        "每次处理下一处冲突。变基时当前侧是基线，对方是正在重放的提交。" => {
            "Resolve one conflict at a time. During rebase, current is the base and incoming is the replayed commit."
        }
        "合并结果" => "Merge result",
        "Git 日志" => "Git log",
        "在终端中打开" => "Open in Terminal",
        "无法在终端中打开项目目录" => "Could not open the project folder in the terminal",
        "刷新日志" => "Refresh log",
        "最大化或还原" => "Maximize or restore",
        "隐藏 Git 日志" => "Hide Git log",
        "正在读取提交…" => "Loading commits…",
        "暂无提交" => "No commits",
        "加载更多提交" => "Load more commits",
        "复制提交 ID" => "Copy commit ID",
        "关闭文件列表" => "Close file list",
        "找不到用户目录" => "Home directory unavailable",
        "有未保存的请求或运行任务，仍要退出吗？" => {
            "Unsaved requests or running tasks remain. Quit anyway?"
        }
        "放弃并退出" => "Discard and quit",
        "项目打开失败" => "Could not open project",
        "重试" => "Retry",
        "处理 Git 冲突" => "Resolve Git conflicts",
        "选择其他工作区" => "Choose another workspace",
        "未能读取标签，请重新加载项目" => "Could not load tab. Reload the project.",
        "超时请填写毫秒数" => "Enter the timeout in milliseconds",
        "该请求正在运行" => "This request is already running",
        "需在当前标签重新选择上传文件" => "Select the upload files again in this tab",
        "后台请求中断" => "Request interrupted",
        "请求已取消或已切换，保留原变量" => {
            "Request canceled or changed. Variables were preserved."
        }
        "请等待 Git 完成写入" => "Wait for Git to finish writing",
        "正在导入，请完成后再修改项目文件" => {
            "Wait for import to finish before changing project files"
        }
        "导入任务中断，请重新加载项目" => "Import interrupted. Reload the project.",
        "请先取消固定" => "Unpin this tab first",
        "绑定接口已移入回收站" => "Linked request is in the trash",
        "本地变量不可用，请检查本地文件和钥匙串后重新打开项目" => {
            "Check local files and Keychain, then reopen the project"
        }
        "请等待本地变量加载" => "Wait for local variables to load",
        "包含文件上传，" => "Includes file uploads. ",
        "无环境" => "No environment",
        "  ·  包含文件上传" => "  ·  Includes files",
        "\n… 已截断" => "\n… Truncated",
        "前置操作中断" => "Pre-request steps interrupted",
        "前置" => "Pre-request",
        "后置" => "Post-response",
        "正在运行前置操作" => "Running pre-request steps",
        "确认运行 JavaScript" => "Allow JavaScript?",
        "前置操作预览" => "Pre-request preview",
        "核对实际请求" => "Review outgoing request",
        "脚本可读取变量并更改请求。请核对来源，只授权本次运行。" => {
            "Scripts can read variables and change the request. Check the source before allowing this run."
        }
        "没有发送请求，变量修改不会保留。" => {
            "Preview only. No request sent or variables saved."
        }
        "包含解析后的实际值，请检查目标、请求头和正文。" => {
            "Includes resolved values. Check the destination, headers and body."
        }
        "仅本次运行" => "Allow once",
        "当前请求、环境或项目已变化，请重新发送" => {
            "Request, environment or project changed. Send again."
        }
        "已更新本机变量" => "Local values updated",
        "重新加载" => "Reload",
        "Git 变更" => "Git changes",
        "M0 验证" => "Local lab",
        "新建项目…" => "New project…",
        "打开项目文件夹…" => "Open project folder…",
        "最近项目" => "Recent Projects",
        "搜索项目名称或路径" => "Search projects by name or path",
        "暂无其他最近项目" => "No other recent projects",
        "没有匹配的项目" => "No matching projects",
        "定位到 URL 栏" => "Focus URL bar",
        "管理环境与变量" => "Manage environments and variables",
        "项目与环境设置 · JSON" => "Project and environments · JSON",
        "重新加载磁盘文件" => "Reload from disk",
        "搜索接口" => "Search requests",
        "搜索接口、路径、标签" => "Search requests, paths, tags",
        "清空" => "Clear",
        "收藏" => "Favorites",
        "最近" => "Recent",
        "历史" => "History",
        "回收站" => "Trash",
        "清空历史" => "Clear history",
        "历史不保存请求正文和凭据，发送前请补全并核对" => {
            "History omits bodies and credentials. Review before sending."
        }
        "磁盘文件有冲突，已暂停加载接口" => "Loading paused due to file conflicts",
        "暂无匹配的请求" => "No matching requests",
        "展开或折叠" => "Expand or collapse",
        "在此新建请求" => "New request here",
        "已恢复" => "Restored",
        "标签" => "Tabs",
        "所有标签" => "All tabs",
        "切换主题" => "Toggle light and dark mode",
        "自定义…" => "Custom…",
        "输入 URL 或粘贴 cURL" => "Enter a URL or paste cURL",
        "请求地址" => "Request URL",
        "发送" => "Send",
        "保存" => "Save",
        "临时请求" => "Scratch request",
        "复制 cURL" => "Copy cURL",
        "复制脱敏 cURL" => "Copy redacted cURL",
        "请先选择客户端证书" => "Select a client certificate first",
        "请至少选择 CA 或客户端证书" => "Select a CA or client certificate",
        "PFX / P12 已包含私钥，请移除单独的私钥" => "PFX / P12 includes a private key. Remove the separate key.",
        "复制带 SSL 证书的完整 cURL" => "Copy full cURL with SSL",
        "带证书的 cURL 仅支持 HTTPS 地址" => "Copying cURL with SSL requires an HTTPS URL",
        "复制 cURL 失败" => "Could not copy cURL",
        "未运行前置操作，命令可能与实际发送的请求不同。" => {
            "Pre-request steps were skipped. The sent request may differ."
        }
        "文件请求不复制本机文件路径" => "Cannot copy local file paths for uploads",
        "隐藏常见凭据" => "Hide common credentials",
        "复制完整 cURL（含凭据）" => "Copy full cURL with credentials",
        "发送并下载到新文件…" => "Send and download to a new file…",
        "固定标签" => "Pin tab",
        "取消固定" => "Unpin tab",
        "移到回收站" => "Move to trash",
        "请先保存并结束请求" => "Save and finish the request first",
        "已移到回收站" => "Moved to trash",
        "已复制 cURL · 已隐藏常见凭据，分享前请检查正文" => {
            "cURL copied with common credentials hidden. Check the body before sharing."
        }
        "已复制完整 cURL，可能包含凭据" => {
            "Full cURL copied. It may contain credentials."
        }
        "临时变量" => "Temporary",
        "环境变量" => "Environment",
        "集合变量" => "Collection",
        "全局变量" => "Globals",
        "插入示例" => "Snippets",
        "提取 Token" => "Extract token",
        "断言状态码" => "Check status",
        "断言业务码" => "Check response code",
        "HMAC 签名" => "HMAC signature",
        "时间戳" => "Timestamp",
        "动态请求头" => "Dynamic header",
        "脚本内容" => "Script",
        "脚本随项目保存，请用变量引用密钥。" => {
            "Scripts are saved with the project. Use variables for secrets."
        }
        "支持 {{变量}}" => "Use {{variable}}",
        "小写 Hex" => "Hex (lower)",
        "大写 Hex" => "Hex (upper)",
        "签名原文" => "Input",
        "{{$body}} 或 {{变量}}" => "{{$body}} or {{variable}}",
        "密钥引用" => "Key",
        "变量名称" => "Name",
        "变量值" => "Value",
        "常量或 {{变量}}" => "Value or {{variable}}",
        "秒级时间" => "Seconds",
        "毫秒时间" => "Millis",
        "随机数" => "Random",
        "仅在请求和断言成功后保存到本机" => {
            "Saved locally only when request and checks pass"
        }
        "等于" => "Equals",
        "不等于" => "Not equal",
        "包含" => "Contains",
        "不包含" => "Excludes",
        "存在" => "Exists",
        "不存在" => "Missing",
        "正则匹配" => "Matches",
        "大于" => "Greater than",
        "大于等于" => "At least",
        "小于" => "Less than",
        "小于等于" => "At most",
        "期望值" => "Expected",
        "当前不支持此步骤" => "Unsupported step",
        "状态码" => "Status",
        "耗时 ms" => "Time (ms)",
        "响应正文" => "Body",
        "正则提取" => "Regex",
        "响应目标" => "Response target",
        "添加后置操作" => "Add post-response step",
        "添加前置操作" => "Add pre-request step",
        "从响应提取变量或检查结果" => "Extract variables or check a response",
        "发送前设置参数、签名或运行脚本" => {
            "Set parameters, sign or run a script before sending"
        }
        "步骤操作" => "Step actions",
        "上移" => "Move up",
        "下移" => "Move down",
        "复制步骤" => "Duplicate step",
        "删除步骤" => "Delete step",
        "公共操作" => "Shared steps",
        "运行前置预览" => "Preview steps",
        "返回接口" => "Back to request",
        "保存公共操作" => "Save shared steps",
        "接口 → 目录 → 集合 → 项目" => "Request → Folder → Collection → Project",
        "集合 → 目录 → 接口 → 项目" => "Collection → Folder → Request → Project",
        "项目 → 集合 → 目录 → 接口" => "Project → Collection → Folder → Request",
        "公共操作已保存" => "Shared steps saved",
        "本地变量存储不可用" => "Local storage unavailable",
        "钥匙串写入失败，本地修改仅在本次会话生效" => {
            "Could not save to Keychain. Local values will last for this session only."
        }
        "未能读取本机钥匙串，请解锁后重新打开项目" => {
            "Unlock the keychain and reopen the project"
        }
        "本地变量格式不正确" => "Invalid local variables",
        "当前只在会话内保存本地值" => "Local values last for this session only",
        "无环境 · 本地" => "No environment · Local",
        "新环境" => "New environment",
        "运行期间本地变量已改变，请重新打开环境管理" => {
            "Local variables changed. Reopen environments."
        }
        "环境名不能为空或重复" => "Environment names must be unique and nonempty",
        "集合已移除" => "Collection removed",
        "无环境时只能保存本地值" => {
            "Without an environment, only local values can be saved"
        }
        "环境管理" => "Environments",
        "新建环境" => "New environment",
        "返回请求" => "Back to requests",
        "复制环境" => "Duplicate environment",
        "确认删除环境" => "Confirm deletion",
        "删除环境" => "Delete environment",
        "环境名称" => "Name",
        "变量" => "Variables",
        "搜索变量" => "Find variables",
        "显示或隐藏变量值" => "Show or hide variable values",
        "添加变量" => "Add variable",
        "变量名" => "Name",
        "共享值 · Git" => "Shared · Git",
        "本地值 · 优先" => "Local · Override",
        "共享值" => "Shared",
        "使用共享值" => "Use shared",
        "删除变量" => "Delete variable",
        "本地值优先，仅保存到本机钥匙串。共享值随 Git 同步。" => {
            "Local values override shared values and stay in Keychain. Git syncs shared values."
        }
        "本地值不进入 Git" => "Local values stay out of Git",
        "保存并切换" => "Save and switch",
        "请先完成本机变量加载" => "Wait for local values to load",
        "变量已应用" => "Variables applied",
        "请求预览" => "Preview",
        "跳到首行" => "Jump to first row",
        "跳到末行" => "Jump to last row",
        "添加参数" => "Add parameter",
        "本机请求 · 预览" => "Local request · Preview",
        "移除参数" => "Remove parameter",
        "响应体" => "Body",
        "等待响应" => "Waiting",
        "示例响应" => "Example response",
        "复制当前预览" => "Copy preview",
        "参数已变更，下方仍为上次请求的结果。" => {
            "Parameters changed. Showing the previous response."
        }
        "仅预览前 16 KiB" => "Preview limited to 16 KiB",
        "发送后分段读取 100 MiB" => "Stream 100 MiB after sending",
        "本地示例 · 尚未发送" => "Local example · Not sent",
        "目标" => "Target",
        "127.0.0.1 · 仅限本机临时端口" => "127.0.0.1 · Temporary local port only",
        "请求路径" => "Request path",
        "HTTP 状态" => "HTTP status",
        "内容类型" => "Content type",
        "已接收" => "Received",
        "首个数据块" => "First chunk",
        "总耗时" => "Total time",
        "发送后可查看状态、耗时与实际接收字节。" => {
            "Send to see status, timing and bytes received."
        }
        "收起侧栏  ⌘B" => "Hide sidebar  ⌘B",
        "侧栏视图" => "Sidebar view",
        "接口" => "Requests",
        "搜索" => "Search",
        "搜索接口  ⌘K" => "Search requests  ⌘K",
        "最近发送" => "Recent",
        "切换本地项目" => "Switch project",
        "本地项目" => "Local projects",
        "新建回显请求  ⌘T" => "New echo request  ⌘T",
        "折叠或展开全部" => "Expand or collapse all",
        "名称或路径" => "Name or path",
        "图书管理" => "Libraries",
        "本机验证" => "Local tests",
        "暂无接口" => "No requests",
        "没有匹配的接口" => "No matching requests",
        "本次会话尚未发送请求" => "No requests sent in this session",
        "兼容样本" => "Samples",
        "查看三份合成样本校验结果" => "Review checks for three synthetic samples",
        "未通过" => "Failed",
        "展开侧栏  ⌘B" => "Show sidebar  ⌘B",
        "关闭标签  ⌘W" => "Close tab  ⌘W",
        "全部标签" => "All tabs",
        "切换左右或上下分屏，窄窗口自动上下分屏" => {
            "Switch layout. Narrow windows stack panels."
        }
        "切换晴昼 / 夜航" => "Toggle light and dark mode",
        "本机请求路径" => "Local request path",
        "发送到临时回环服务  ⌘Enter" => "Send to temporary loopback server  ⌘Enter",
        "从侧栏选择接口，或新建一个临时回显请求。" => {
            "Choose a request in the sidebar or start a new echo request."
        }
        "新建请求" => "New request",
        "查看示例项目" => "View sample project",
        "本机回环" => "Loopback",
        "兼容样本检查" => "Sample compatibility",
        "对比合成文件的接口名称、方法与路径。不会读取个人项目。" => {
            "Check names, methods and paths in synthetic samples. Your projects stay untouched."
        }
        "Apifox 项目" => "Apifox project",
        "重新校验" => "Check again",
        "上次未正常退出" => "Previous session interrupted",
        "可恢复项目和内置标签的位置。临时参数与响应不会写入磁盘。" => {
            "Restore the project and built-in tabs. Temporary parameters and responses stay off disk."
        }
        "跳过" => "Skip",
        "恢复位置" => "Restore session",
        "新请求" => "New request",
        "我的接口" => "My requests",
        "失败" => "Failed",
        "设置变量" => "Set variable",
        "清除变量" => "Unset variable",
        "设置请求头" => "Set header",
        "设置查询参数" => "Set query parameter",
        "生成签名" => "Sign",
        "提取变量" => "Extract variable",
        "自定义脚本" => "Custom script",
        "变量替换前" => "Before substitution",
        "变量替换后" => "After substitution",
        "允许脚本立即请求以下来源，留空禁止" => {
            "Allow immediate requests to these origins. Leave blank to block."
        }
        "https://example.com，多个来源用空格分隔" => {
            "https://example.com (space-separated origins)"
        }
        "允许的子请求来源" => "Allowed script origins",
        "未知步骤" => "Unknown step",
        "版本列表" => "List editions",
        "图书信息" => "Library profile",
        "参数回显" => "Echo parameters",
        "订阅" => "Subscribe",
        "取消订阅" => "Unsubscribe",
        "发布" => "Publish",
        "发布主题" => "Publish topic",
        "订阅主题" => "Topic filter",
        "订阅 QoS" => "Subscribe QoS",
        "发布 QoS" => "Publish QoS",
        "已连接" => "Connected",
        "事件名称" => "Event name",
        "发送事件" => "Send event",
        "SSE 地址" => "SSE URL",
        "请求方法" => "Request method",
        "协议版本" => "Protocol version",
        "保活间隔应为 5 至 65535 秒" => "Keep Alive must be 5 to 65535 seconds",
        "实时事件流" => "Event stream",
        "大响应 · 100 MiB" => "Large response · 100 MiB",
        "万行参数表" => "10,000 parameters",
        "图书服务" => "Orbit Books",
        "空白项目" => "Blank project",
        "请输入完整的 HTTP 或 HTTPS 地址" => "Enter a complete HTTP or HTTPS URL",
        "仅允许 HTTP/HTTPS，认证请使用认证选项" => {
            "Use HTTP or HTTPS and set credentials under Auth"
        }
        "请求超时" => "Request timed out",
        "连接失败，请检查地址、网络或证书" => {
            "Connection failed. Check the URL, network or certificate."
        }
        "无效的 HTTP 方法" => "Invalid HTTP method",
        "超时应为 0 至 3600000 毫秒" => "Timeout must be between 0 and 3,600,000 ms",
        "请先确认请求体类型" => "Choose a body type first",
        "缺少认证信息" => "Missing credentials",
        "认证类型未知或 API Key 缺少名称" => "Invalid auth type or missing API key name",
        "请求头名称无效" => "Invalid header name",
        "需重新选择本机文件" => "Select the local file again",
        "请选择普通上传文件" => "Select a regular file to upload",
        "文件名无效" => "Invalid file name",
        "已停止跨来源重定向，请检查目标后新建请求" => {
            "Cross-origin redirect stopped. Check the target and start a new request."
        }
        "重定向次数超过 8 次" => "Too many redirects (limit 8)",
        "下载目标已存在，请另选文件名" => "File already exists. Choose another name.",
        "已取消" => "Canceled",
        "路径参数没有填写" => "Missing path parameters",
        "变量缺少右花括号" => "Missing closing braces for variable",
        "变量循环引用或嵌套过深" => "Circular or deeply nested variable reference",
        "变量展开过大" => "Expanded value too large",
        "环境不存在" => "Environment not found",
        "变量名无效" => "Invalid variable name",
        "请求或断言失败，保留原变量" => {
            "Request or check failed. Existing variables were kept."
        }
        "未找到提取目标" => "Extraction target not found",
        "响应不是 JSON" => "Response is not JSON",
        "脚本执行超时" => "Script timed out",
        "脚本断言失败" => "Script assertion failed",
        "脚本错误，请检查语法、变量和支持的 API" => {
            "Script error. Check syntax, variables and supported APIs."
        }
        "签名密钥未填写" => "Signing key required",
        "脚本断言" => "Script assertion",
        "通过" => "Passed",
        _ => label,
    }
}

// 只处理执行器返回的状态与错误，不对请求和响应正文做替换。
pub fn notice(text: &str) -> std::borrow::Cow<'_, str> {
    if !english() {
        return text.into();
    }
    for (key, prefix) in [
        ("缺少变量 ", "Missing variable"),
        ("缺少必填参数 ", "Missing required parameter"),
        ("缺少路径参数 ", "Missing path parameter"),
    ] {
        if let Some(name) = text.strip_prefix(key) {
            return format!("{prefix} {name}").into();
        }
    }
    let (status, body) = match text.split_once("  ") {
        Some((state @ ("通过" | "失败"), body)) => (tr(state), body),
        _ => ("", text),
    };
    if let Some(test) = body.strip_prefix("脚本断言 · ") {
        return format!("{status}  Script assertion · {test}").into();
    }
    if let Some((head, rest)) = body.split_once(" · ")
        && let Some((phase @ ("前置" | "后置"), number)) = head.split_once(' ')
    {
        let (step, reason) = rest.split_once(" · ").unwrap_or((rest, ""));
        let mut line = format!("{status}  {} {number} · {}", tr(phase), tr(step));
        if !reason.is_empty() {
            line.push_str(" · ");
            if let Some(target) = reason.strip_suffix(" 断言不通过") {
                line.push_str(&format!("Assertion failed for {target}"));
            } else {
                line.push_str(tr(reason));
            }
        }
        return line.into();
    }
    tr(text).into()
}
