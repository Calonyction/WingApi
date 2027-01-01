//! 最小只读兼容样本。只抽取名称、方法和路径，不加载文件引用和脚本。
use serde_json::Value;
use wingapi_domain::Operation;

pub const SAMPLES: [(&str, &str); 3] = [
    ("Apifox", include_str!("../../../fixtures/apifox.json")),
    ("Postman", include_str!("../../../fixtures/postman.json")),
    ("OpenAPI", include_str!("../../../fixtures/openapi.json")),
];

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str, String> {
    v[k].as_str()
        .filter(|x| !x.is_empty())
        .ok_or_else(|| format!("缺少字段 {k}"))
}

fn directory(items: &Value, children: &str, out: &mut Vec<Operation>) -> Result<(), String> {
    for entry in items.as_array().ok_or("接口目录必须为数组")? {
        if let Some(nested) = entry.get(children) {
            directory(nested, children, out)?;
            continue;
        }
        let (method, path) = if children == "items" {
            let api = &entry["api"];
            (field(api, "method")?, field(api, "path")?)
        } else {
            let request = &entry["request"];
            let url = &request["url"];
            let raw = if let Some(s) = url.as_str() {
                s
            } else {
                field(url, "raw")?
            };
            (
                field(request, "method")?,
                raw.strip_prefix("{{baseUrl}}").unwrap_or(raw),
            )
        };
        out.push(Operation {
            name: field(entry, "name")?.to_owned(),
            method: method.to_ascii_uppercase(),
            path: path.to_owned(),
        });
    }
    Ok(())
}

pub fn inspect(input: &str) -> Result<Vec<Operation>, String> {
    let v: Value = serde_json::from_str(input).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(tree) = v.get("apiCollection") {
        directory(tree, "items", &mut out)?;
    } else if let Some(items) = v.get("item") {
        directory(items, "item", &mut out)?;
    } else if v["openapi"].is_string() {
        for (path, items) in v["paths"].as_object().ok_or("缺少 paths")? {
            for (method, operation) in items.as_object().ok_or("路径格式错误")? {
                if !matches!(
                    method.as_str(),
                    "get" | "put" | "delete" | "post" | "patch" | "options" | "head" | "trace"
                ) {
                    return Err(format!("尚未支持路径属性 {method}"));
                }
                out.push(Operation {
                    name: field(operation, "summary")?.to_owned(),
                    method: method.to_ascii_uppercase(),
                    path: path.clone(),
                });
            }
        }
    } else {
        return Err("未识别接口格式".into());
    }
    out.sort_by(|a, b| (&a.path, &a.method).cmp(&(&b.path, &b.method)));
    if out.is_empty() {
        return Err("未找到接口".into());
    }
    Ok(out)
}

pub fn verify() -> Result<Vec<Operation>, String> {
    let expected: Vec<Operation> =
        serde_json::from_str(include_str!("../../../fixtures/expected.json"))
            .map_err(|e| e.to_string())?;
    for (name, raw) in SAMPLES {
        if inspect(raw)? != expected {
            return Err(format!("{name} 样本不一致"));
        }
    }
    Ok(expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeatable() {
        let v = verify().unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].path, wingapi_domain::PAGE);
        for (_, raw) in SAMPLES {
            assert_eq!(inspect(raw), inspect(raw))
        }
    }
    #[test]
    fn rejects_incomplete() {
        for s in [
            r#"{"item":[{}]}"#,
            r#"{"apiCollection":[]}"#,
            r#"{"openapi":"3.1.0","paths":{"/":{"get":{}}}}"#,
        ] {
            assert!(inspect(s).is_err())
        }
    }
}

pub mod import;
pub mod project;
