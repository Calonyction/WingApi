//! JSON 供 AI 读取，写操作按读取版本校验。站点仅引用明确选择的接口。
use super::commands::{flag, input, option};
use serde_json::{Value, json};
use std::path::Path;
use wingapi_app::{
    api::*,
    docs::book::{self, Entry, Outline, Page},
};

pub(super) fn run(root: &Path, mut args: Vec<String>) -> Result<Value> {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "-h" | "--help") {
        return Ok(json!({
            "usage":"wingapi [--project DIR] docs <command> [--site ID] [--lang zh-CN|en]",
            "commands":["sites","list","tree","set-tree FILE|- --if-match VERSION [--dry-run]","translations","get ID [--raw]","generate ID [--raw]","check ID [FILE|-]","preview ID [FILE|-]","set ID FILE|- --if-match VERSION [--dry-run]","validate","build --output NEW.html [--dry-run]","build --format site --output NEW_DIR [--dry-run]"],
            "outline":{"id":"main","title":"书库文档","en":"Libraries","entries":[{"id":"index","kind":"page","title":"简介","en":"Introduction"},{"id":"shelves","kind":"chapter","title":"书单","en":"Shelves"},{"id":"op_create","kind":"api","title":"创建书单","en":"Create shelf"}]},
            "workflow":"tree -> edit outline -> set-tree using tree.version (new sites: --site ID --if-match new). Use existing operation IDs from list. get ID -> edit markdown -> preview -> set with get.version. Use --lang en for English, check translations and validate before build. Changes to shared page IDs affect all referencing sites.",
            "syntax":["# Heading","> Quote","- List","| Table |","jsonc: // description @required or @optional","<Api ref=\"op_create\" />","<Params />","<RequestBody />","<Responses />"]
        }));
    }
    let cmd = args.remove(0);
    let raw = flag(&mut args, "--raw");
    let dry = flag(&mut args, "--dry-run");
    let expected = option(&mut args, "--if-match")?;
    let site = option(&mut args, "--site")?;
    let name = site.as_deref().unwrap_or("main");
    let lang = option(&mut args, "--lang")?.unwrap_or_else(|| "zh-CN".into());
    let en = lang == "en";
    let bad = "请检查参数，参见 wingapi docs help";
    if !matches!(lang.as_str(), "en" | "zh-CN")
        || !api_docs::valid_id(name)
        || (raw && !matches!(cmd.as_str(), "get" | "generate"))
        || (dry && !matches!(cmd.as_str(), "set" | "set-tree" | "build"))
        || (expected.is_some() && !matches!(cmd.as_str(), "set" | "set-tree"))
    {
        return Err(bad.into());
    }
    let ws = Workspace::open(root)?;
    if cmd == "sites" && args.is_empty() {
        return Ok(json!({"sites":book::sites(&ws)?}));
    }
    if cmd == "list" && args.is_empty() {
        let mut rows = vec![];
        for item in ws
            .items
            .iter()
            .filter(|d| d.kind == "Operation" && !d.deleted)
        {
            let file = Entry::api(item).file(en);
            rows.push(json!({"id":item.id,"name":item.name,"collectionId":item.service,"exists":document_source::read_file(root,&file)?.is_some(),"file":file}));
        }
        return Ok(json!({"items":rows}));
    }
    let conflict = "文档或接口版本不匹配，请重新读取后合并";
    if cmd == "set-tree" && args.len() == 1 {
        let mut next: Outline =
            serde_json::from_str(&input(&args[0])?).map_err(|e| e.to_string())?;
        if next.id != name {
            return Err("站点 ID 不匹配".into());
        }
        let exists = document_source::read_file(&ws.root, &next.file())?.is_some();
        if expected.as_deref() == Some("new") && !exists && name != "main" {
            next.original = None;
        } else {
            let prev = Outline::load(&ws, name)?;
            if expected.as_deref() != Some(&prev.revision(&ws)) {
                return Err(conflict.into());
            }
            next.original = prev.original;
        }
        next.validate_apis(&ws)?;
        if !dry {
            next.save(&ws)?
        }
        return Ok(json!({"valid":true,"outline":next,"version":next.revision(&ws),"dryRun":dry}));
    }
    let tree = Outline::load(&ws, name)?;
    match cmd.as_str() {
        "tree" if args.is_empty() => {
            return Ok(json!({"outline":tree,"file":tree.file(),"version":tree.revision(&ws)}));
        }
        "translations" if args.is_empty() => {
            let mut items = vec![];
            for e in &tree.entries {
                let status = if e.kind == "chapter" {
                    if e.en.is_empty() {
                        "missing"
                    } else {
                        "current"
                    }
                } else {
                    let p = Page::load(&ws, e, true)?;
                    if !p.exists {
                        "missing"
                    } else if p.stale {
                        "outdated"
                    } else {
                        "current"
                    }
                };
                items.push(json!({"id":e.id,"status":status,"missingTitle":e.en.trim().is_empty()}))
            }
            return Ok(json!({"site":name,"items":items}));
        }
        "build" | "validate" => {
            let output = option(&mut args, "--output")?;
            let option_format = option(&mut args, "--format")?;
            if !args.is_empty() || (cmd == "build") != output.is_some() {
                return Err(bad.into());
            }
            let format = option_format.as_deref().unwrap_or("html");
            if !matches!(format, "site" | "html") || (cmd == "validate" && option_format.is_some())
            {
                return Err(bad.into());
            }
            if format == "site" || cmd == "validate" {
                let directory = output.as_deref().filter(|_| !dry).map(Path::new);
                let mut size = 0;
                let mut written = std::collections::BTreeSet::new();
                let mut created = false;
                let result = book::compile(&ws, &tree, None, |key, body| {
                    if !written.insert(key.to_owned()) {
                        return Ok(());
                    }
                    let body = body.ok_or("缺少页面")?;
                    size += body.len();
                    if let Some(dir) = directory {
                        if !created {
                            std::fs::create_dir(dir).map_err(|e| e.to_string())?;
                            created = true;
                            std::fs::create_dir(dir.join("details")).map_err(|e| e.to_string())?;
                        }
                        book::export(
                            &dir.join(format!("details/{key}.json")),
                            std::str::from_utf8(body).map_err(|e| e.to_string())?,
                        )?;
                    }
                    Ok(())
                })
                .and_then(|site| {
                    size += site.html.len();
                    if let Some(dir) = directory {
                        book::export(&dir.join("index.html"), &site.html)?;
                    }
                    Ok(())
                });
                if let Err(err) = result {
                    if created && let Some(dir) = directory {
                        for key in written {
                            let _ = std::fs::remove_file(dir.join(format!("details/{key}.json")));
                        }
                        let _ = std::fs::remove_dir(dir.join("details"));
                        let _ = std::fs::remove_dir(dir);
                    }
                    return Err(err);
                }
                return Ok(
                    json!({"site":name,"valid":true,"bytes":size,"output":output,"dryRun":dry}),
                );
            }
            let html = book::build(&ws, &tree)?;
            if let Some(path) = &output
                && !dry
            {
                book::export(Path::new(path), &html)?
            }
            return Ok(
                json!({"site":name,"valid":true,"bytes":html.len(),"output":output,"dryRun":dry}),
            );
        }
        _ => {}
    }
    let key = args.first().ok_or(bad)?;
    let entry = if site.is_some() || tree.entries.iter().any(|e| e.id == *key) {
        tree.entry(key)?.clone()
    } else {
        Entry::api(ws.find(key)?)
    };
    let page = Page::load(&ws, &entry, en)?;
    let mut result = json!({"id":entry.id,"name":entry.name(en),"file":entry.file(en),"exists":page.exists,"lang":lang,"outdated":page.stale,"version":page.version});
    let text = match (cmd.as_str(), args.len()) {
        ("get", 1) => {
            if page.exists {
                page.text.clone()
            } else {
                String::new()
            }
        }
        ("generate", 1) => book::generate(&entry, &page.item, en),
        ("check" | "preview", 1) if page.exists => page.text.clone(),
        ("check" | "preview" | "set", 2) => input(&args[1])?,
        _ => return Err(bad.into()),
    };
    if raw {
        use std::io::Write;
        std::io::stdout()
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?;
        return Ok(Value::Null);
    }
    if matches!(cmd.as_str(), "get" | "generate") {
        result["markdown"] = json!(text);
        if en {
            result["sourceMarkdown"] = json!(page.source)
        }
        return Ok(result);
    }
    let blocks = api_docs::parse(&text, &page.item, &ws.doc_models(&page.item)?)?;
    tree.references(&blocks)?;
    result["valid"] = json!(true);
    let changed = !page.exists || page.stale || page.text != text;
    result["changed"] = json!(changed);
    if cmd == "preview" || dry {
        result["blocks"] = json!(blocks)
    }
    if cmd == "set" {
        if expected.as_deref() != Some(&page.version) {
            return Err(conflict.into());
        }
        result["dryRun"] = json!(dry);
        if changed && !dry {
            page.store(&ws, &text)?;
            result["version"] = json!(Page::load(&ws, &entry, en)?.version);
            result["exists"] = json!(true);
            result["outdated"] = json!(false);
        }
    }
    Ok(result)
}
