//! 一次打开项目，校验整批路由后再用工作区事务发布。模型或文件不能更改目标地址。
use super::*;
use crate::commands::flag;
use std::collections::{BTreeMap, HashMap, HashSet};
use wingapi_app::api::Item;

const LIMIT: usize = 1000;
const MAX_BYTES: usize = 32 * 1024 * 1024;

pub(super) fn run(root: &Path, action: &str, mut args: Vec<String>) -> Result<Value> {
    let replace = flag(&mut args, "--replace");
    let ws = Workspace::open(root)?;
    let revision = ws.revision()?;
    let lookup: HashMap<_, _> = ws
        .items
        .iter()
        .filter(|it| !it.deleted)
        .map(|it| (it.id.as_str(), it))
        .collect();
    let find = |id: &str| -> Result<&Item> {
        let item = lookup
            .get(id)
            .copied()
            .ok_or_else(|| format!("找不到接口 ID · {id}"))?;
        if !item.protocol.eq_ignore_ascii_case("http") || item.kind != "Operation" {
            return Err(format!("请指定 HTTP 原接口 ID · {id}"));
        }
        Ok(item)
    };

    let mut skipped = vec![];
    let (items, apply) = if action == "batch" {
        let dry = flag(&mut args, "--dry-run");
        let [source] = args.as_slice() else {
            return Err("请指定批量配置文件或 -".into());
        };
        let text = input(source)?;
        if text.len() > MAX_BYTES {
            return Err("批量配置不能超过 32 MiB".into());
        }
        let mut value: Value =
            serde_json::from_str(&text).map_err(|_| "批量配置不是有效的 JSON")?;
        if let Value::Object(map) = &mut value {
            if map
                .keys()
                .any(|k| !matches!(k.as_str(), "revision" | "items" | "skipped"))
            {
                return Err("批量配置存在未知字段".into());
            }
            if map.get("revision").is_some_and(|v| v != &revision) {
                return Err("项目已变化，请重新生成或核对 Mock".into());
            }
            value = map.remove("items").ok_or("缺少 items")?;
        }
        let Value::Array(items) = value else {
            return Err("请提供 Mock 数组".into());
        };
        (items, !dry)
    } else {
        let collection = option(&mut args, "--collection")?;
        let all = flag(&mut args, "--all");
        let model = option(&mut args, "--model")?;
        let instruction = option(&mut args, "--prompt")?;
        let apply = flag(&mut args, "--apply");
        if action == "describe" && (model.is_some() || instruction.is_some() || apply) {
            return Err("mock describe 只读取接口结构".into());
        }
        if args.iter().any(|s| s.starts_with('-'))
            || usize::from(all) + usize::from(collection.is_some()) + usize::from(!args.is_empty())
                != 1
        {
            return Err("请指定接口 ID 列表、--collection ID 或 --all 中的一项".into());
        }
        if let Some(id) = &collection
            && !ws.manifest.services.iter().any(|s| s.id == *id)
        {
            return Err("找不到指定的 Collection ID".into());
        }
        if args.is_empty() {
            args.extend(
                ws.items
                    .iter()
                    .filter(|it| {
                        !it.deleted
                            && it.kind == "Operation"
                            && it.protocol.eq_ignore_ascii_case("http")
                            && collection.as_ref().is_none_or(|id| &it.service == id)
                    })
                    .map(|it| it.id.clone()),
            );
        }
        let mut seen = HashSet::new();
        let mut contexts = Vec::new();
        let mut size = 0;
        for id in &args {
            if !seen.insert(id) {
                return Err(format!("重复的接口 ID · {id}"));
            }
            let item = find(id)?;
            if !replace && item.responses.iter().any(|r| r["mock"] == true) {
                skipped.push(id.clone());
                continue;
            }
            let context = wingapi_app::automation::mock_context(item);
            size += context.to_string().len();
            if contexts.len() >= LIMIT || size > MAX_BYTES {
                return Err("生成范围过大，请按集合或 ID 分批处理".into());
            }
            contexts.push(context);
        }
        if action == "describe" || contexts.is_empty() {
            return Ok(json!({"revision":revision,"items":contexts,"skipped":skipped}));
        }
        let model =
            model.ok_or("请用 --model 指定本机 Ollama 模型，或使用 mock describe 配合 AI 助手")?;
        let rows = mock::generate(
            &model,
            &contexts,
            instruction.as_deref().unwrap_or_default(),
        )?;
        (rows, apply)
    };

    if items.is_empty() || items.len() > LIMIT {
        return Err(format!("每批请提供 1–{LIMIT} 个接口"));
    }
    let mut edits = BTreeMap::new();
    for (n, mut row) in items.into_iter().enumerate() {
        let obj = row
            .as_object_mut()
            .ok_or_else(|| format!("第 {} 项必须是对象", n + 1))?;
        let id = obj
            .remove("id")
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or("缺少接口 ID")?;
        let original = find(&id)?;
        if edits.contains_key(&id) {
            return Err(format!("重复的接口 ID · {id}"));
        }
        if !replace && original.responses.iter().any(|r| r["mock"] == true) {
            return Err(format!("{id} 已有 Mock，覆盖或移除请明确指定 --replace"));
        }
        let mut item = original.clone();
        if obj.get("remove") == Some(&Value::Bool(true)) && obj.len() == 1 {
            item.responses.retain(|r| r["mock"] != true);
            if item.responses.len() == original.responses.len() {
                return Err(format!("{id} 没有 Mock"));
            }
        } else {
            if obj.contains_key("method") || obj.contains_key("path") || !obj.contains_key("body") {
                return Err(format!("{id} 需提供 body，不能指定 method 或 path"));
            }
            obj.insert("method".into(), json!(item.request.method));
            obj.insert("path".into(), json!(mock::request_path(&item.request.path)));
            let route: Route =
                serde_json::from_value(row).map_err(|_| format!("{id} 的 Mock 字段或类型无效"))?;
            route.save(&mut item).map_err(|e| format!("{id} · {e}"))?;
        }
        edits.insert(id, item);
    }
    // 新旧规则一起检查，避免把重复方法和路径写入可启动的项目。
    project_table(&ws, &edits)?;
    if action == "generate" && !apply {
        // 预览直接移出已脱敏的响应，跳过 YAML 写入计划。
        let mut preview = Vec::with_capacity(edits.len());
        for (id, item) in edits {
            let mut response = item
                .responses
                .into_iter()
                .find(|r| r["mock"] == true)
                .ok_or("缺少生成的 Mock")?;
            let fields = response.as_object_mut().ok_or("无效的 Mock")?;
            fields.remove("mock");
            fields.insert("id".into(), Value::String(id));
            preview.push(response);
        }
        let mut result = json!({"revision":revision,"skipped":skipped});
        result["items"] = Value::Array(preview);
        return Ok(result);
    }
    let tx = ws.transaction(&ws.manifest, &edits, &Default::default())?;
    let changed = tx.count();
    if apply && changed > 0 {
        tx.apply(&ws, &revision, || Ok(()))?;
    }
    let mut report = json!({"dryRun":!apply,"changed":changed,"ids":edits.keys().collect::<Vec<_>>(),"skipped":skipped});
    if apply && changed > 0 {
        refresh(root, &mut report);
    }
    Ok(report)
}
