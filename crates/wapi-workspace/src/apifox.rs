//! Apifox 项目和快捷请求共用目录遍历。模块按 ID 匹配，变量值等用户选择存储位置。
use super::*;

pub(super) fn matches(v: &V) -> bool {
    v.get("apiCollection").is_some()
        || (v.get("apifoxProject").is_some() && v["requestCollection"].is_array())
}

pub(super) fn settings<'a>(v: &'a V, ctx: &mut ImportContext<'a>, out: &mut Batch) {
    if out.include_steps {
        for entry in list(&v["commonScripts"]) {
            let key = txt(&entry["id"]);
            if let Some(src) = entry["content"].as_str().filter(|s| !s.is_empty())
                && !key.is_empty()
            {
                ctx.sources.insert(key, src);
            }
        }
    }
    for module in list(&v["moduleSettings"]) {
        let id = txt(&module["id"]);
        if !id.is_empty() && ctx.modules.insert(id, module).is_some() {
            out.notes.push("模块 ID 重复，请核对模块名称和变量".into());
        }
    }
}

pub(super) fn scope(node: &V, module: Option<&V>, path: &str, out: &mut Batch) -> Vars {
    let mut values = variables(&node["variable"]);
    if path.is_empty() {
        for group in list(&node["globalVariables"]) {
            values.extend(variables(&group["variables"]));
        }
    }
    if let Some(module) = module {
        values.extend(variables(&module["moduleVariables"]));
    }
    if values.is_empty() {
        return values;
    }
    let template = values
        .keys()
        .map(|key| (key.clone(), placeholder(key)))
        .collect();
    out.local_keys.scopes.insert(path.into(), values);
    template
}

pub(super) fn environments(source: &V, out: &mut Batch) {
    for env in list(source) {
        let name = txt(&env["name"]);
        if name.trim().is_empty() || out.environments.contains_key(&name) {
            out.notes.push("环境名无效或重复，已跳过".into());
            continue;
        }
        let mut values = variables(&env["variables"]);
        if let Some(url) = env["baseUrl"].as_str() {
            values.insert("baseUrl".into(), url.into());
        }
        if values.is_empty() {
            out.notes
                .push(format!("环境 {name} 无法识别的内容需手动补充"));
        }
        let original = values.clone();
        clean_vars(&mut values);
        for var in list(&env["variables"]) {
            let key = pick(var, &["key", "name"]);
            if (var["type"] == "secret"
                || var["isSecret"] == true
                || populated(&var["securityType"]))
                && let Some(value) = values.get_mut(&key)
            {
                *value = placeholder(&key);
            }
        }
        let masked: Vars = original
            .into_iter()
            .filter(|(k, v)| values[k] != *v)
            .collect();
        if !masked.is_empty() {
            out.local_keys.environments.insert(name.clone(), masked);
        }
        out.environments.insert(name, values);
    }
}

pub(super) fn project(
    v: &V,
    col: &mut Collection,
    ctx: &mut ImportContext<'_>,
    out: &mut Batch,
) -> Result<()> {
    if let Some(nodes) = v.get("apiCollection") {
        visit(nodes, col, "", "apiCollection", Source::Apifox, ctx, out)?;
    }
    let quick = &v["requestCollection"];
    let before = out.items.len();
    if quick.is_array() {
        visit(quick, col, "", "requestCollection", Source::Quick, ctx, out)?;
    } else if populated(quick) {
        out.notes
            .push("$.requestCollection 格式无法识别，未导入".into());
    }
    let count = out.items.len() - before;
    if count > 0 {
        out.notes
            .insert(0, format!("接口总数包含 {count} 条快捷请求"));
    }
    let relative = out
        .items
        .iter()
        .filter(|d| d.request.path.starts_with('/') && !d.request.path.starts_with("//"))
        .count();
    if relative > 0
        && !out
            .environments
            .values()
            .any(|vars| vars.get("baseUrl").is_some_and(|s| !s.trim().is_empty()))
    {
        out.notes.insert(
            0,
            format!("{relative} 条请求使用相对路径，未导入环境地址。请按服务配置 baseUrl。"),
        );
    }
    Ok(())
}
