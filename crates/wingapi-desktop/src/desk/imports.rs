//! 导入预览不运行脚本。只有用户确认且工作区写入成功才提交本地值。
use super::*;
use wingapi_app::storage::Storage;

#[derive(Default)]
pub(in crate::desk) struct Options {
    pub storage: Storage,
    scripts: bool,
}

pub(in crate::desk) fn preview(text: &str, include: bool) -> Result<(String, Batch)> {
    let (b, _) = inspect_import(text, include).map_err(|e| notice(&e).to_string())?;
    Ok(report(b))
}

pub(in crate::desk) fn report(b: Batch) -> (String, Batch) {
    let mut summary = b.preview(200);
    if b.items.len() > 200 || b.notes.len() > 200 {
        summary.push_str(&translated!(
            "\n仅预览前 200 条，确认后将导入全部内容",
            "\nPreview limited to 200 entries. All entries will be imported."
        ));
    }
    (summary, b)
}

impl Options {
    pub fn hint() -> String {
        translated!(
            "选择文件或粘贴 Postman、Apifox、OpenAPI、Swagger 或 cURL。不会执行脚本。",
            "Choose a file or paste Postman, Apifox, OpenAPI, Swagger or cURL. Scripts will not run."
        )
    }

    pub fn controls(&mut self, ui: &mut Ui<'_>, b: &Batch) {
        if !b.supports_variable_storage() {
            return;
        }
        if !b.postman_events.is_empty() {
            ui.checkbox(&mut self.scripts, tr("信任来源，启用原集合中已开启的脚本"));
        }
        if b.variable_count() > 0 {
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                ui.text(translated!(
                    "全部 {} 个变量",
                    "All {} variables",
                    b.variable_count()
                ))
                .text_sm();
                variables::storage_menu(ui, &mut self.storage);
            });
            let text = variables::hint(self.storage);
            let t = ui.theme();
            ui.text(if self.storage == Storage::Shared {
                tr("Git 值明文写入项目文件，请勿填写密钥")
            } else {
                tr("变量名保存在项目中，变量值仅保存在本地")
            })
            .text_sm()
            .w_fill()
            .text_color(if self.storage == Storage::Shared {
                t.danger
            } else {
                t.muted_foreground
            })
            .tooltip(text);
        }
    }
    pub fn prepare(&self, b: &mut Batch) -> wingapi_app::hooks::LocalValues {
        if self.scripts {
            b.enable_postman_events();
        }
        self.storage.route(b)
    }
}

// 与发送共用请求组装逻辑，只在后台解析保存的副本。不要执行步骤或输出变量值。
pub(super) fn check(ws: &Workspace, ctx: &Context, service: &str) -> String {
    let mut total = 0;
    let mut ready = 0;
    let mut issues = std::collections::BTreeMap::new();
    for item in ws
        .items
        .iter()
        .filter(|d| d.service == service && !d.deleted)
    {
        total += 1;
        let result = ws
            .resolve_saved(&item.id)
            .and_then(|d| prepare(&ws.manifest, &d, ctx));
        let Err(error) = result else {
            ready += 1;
            continue;
        };
        let reason = if error == "缺少变量 baseUrl" {
            translated!("缺少 baseUrl", "Missing baseUrl")
        } else if error.starts_with("缺少变量 ") {
            translated!("缺少其他变量", "Other missing variables")
        } else if error.contains("前后置操作") {
            translated!("需核对启用的操作", "Active steps require review")
        } else if error.contains("路径参数") {
            translated!("路径参数", "Path parameters")
        } else if error.contains("HTTP") {
            translated!("请求地址", "Request URL")
        } else if error.contains("文件") {
            translated!("文件", "Files")
        } else {
            translated!("其他配置或引用", "Other settings or references")
        };
        *issues.entry(reason).or_insert(0) += 1;
    }
    let mut report = translated!(
        "{} / {} 条请求可组装",
        "{} / {} requests prepared",
        ready,
        total
    );
    for (reason, count) in issues {
        report.push_str(&format!("\n{reason}  ·  {count}"));
    }
    report
}
