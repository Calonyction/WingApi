//! 逐文件转换 Postman 3.0 的 HTTP 集合，沿用 2.x 的请求、变量和脚本导入规则。
use super::*;
use std::{fs, path::Path};

fn pairs(v: &V) -> V {
    match v.as_object() {
        Some(m) => V::Array(
            m.iter()
                .map(|(key, value)| json!({"key":key,"value":value}))
                .collect(),
        ),
        None => v.clone(),
    }
}
fn events(v: &V) -> V {
    V::Array(list(&v["scripts"]).iter().map(|s|{
        let listen=match s["type"].as_str().unwrap_or("").trim_start_matches("http:"){
            "beforeRequest"=>"prerequest","afterResponse"=>"test",other=>other
        };
        json!({"listen":listen,"disabled":s["disabled"],"script":{"exec":s["code"],"type":s["language"],"src":s["src"]}})
    }).collect())
}
fn credentials(v: &V) -> V {
    if v.is_array() {
        return json!({"type":"multiAuth"});
    }
    let mut auth = json!({"type":v["type"]});
    if let Some(t) = v["type"].as_str() {
        auth[t] = pairs(&v["credentials"])
    }
    auth
}
fn body(b: &V) -> V {
    let mode = txt(&b["type"]);
    let value = &b["content"];
    match mode.as_str() {
        "" => V::Null,
        "graphql" => json!({"mode":"graphql","graphql":value}),
        "formdata" | "urlencoded" => json!({"mode":mode,mode.clone():pairs(value)}),
        "text" | "json" | "xml" | "html" | "javascript" | "raw" => {
            json!({"mode":"raw","raw":value.as_str().map(str::to_owned).unwrap_or_else(||value.to_string()),"options":{"raw":{"language":mode}}})
        }
        _ => json!({"mode":mode}),
    }
}
fn order(v: &V) -> f64 {
    v["order"].as_f64().unwrap_or(f64::MAX)
}
fn name(v: &V, fallback: &str) -> String {
    v["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .replace('/', "／")
}
fn valid_dir(p: &Path) -> Result<bool> {
    if p.is_symlink() {
        return Err("Postman 目录不接受符号链接".into());
    }
    Ok(p.is_dir())
}
fn stem<'a>(file: &'a str, kind: &str) -> Option<&'a str> {
    file.strip_suffix(".yaml")
        .or_else(|| file.strip_suffix(".yml"))?
        .strip_suffix(kind)
}
struct Reader {
    bytes: usize,
    entries: usize,
    batch: Batch,
    scripts: ImportContext<'static>,
}
impl Reader {
    fn read(&mut self, path: &Path) -> Result<V> {
        let text = crate::project::read_text(path)?;
        self.bytes += text.len();
        if self.bytes > 128 * 1024 * 1024 {
            return Err("Postman 目录总量超过 128 MiB".into());
        }
        serde_yaml_ng::from_str(&text).map_err(|e| {
            format!(
                "{} YAML 格式错误，位置 {:?}",
                path.display(),
                e.location().map(|l| l.line())
            )
        })
    }
    fn examples(&mut self, path: &Path) -> Result<V> {
        if !valid_dir(path)? {
            return Ok(V::Null);
        }
        let mut rows = Vec::new();
        for f in fs::read_dir(path).map_err(|e| e.to_string())? {
            let p = f.map_err(|e| e.to_string())?.path();
            let Some(label) = stem(p.file_name().unwrap().to_str().unwrap_or(""), ".example")
            else {
                continue;
            };
            let v = self.read(&p)?;
            let r = &v["response"];
            rows.push((order(&v),json!({"name":name(&v,label),"code":r["statusCode"],"body":r["body"]["content"],"_postman_previewlanguage":r["body"]["type"]})));
            if rows.len() > 1000 {
                return Err("单个请求示例超过 1000 条".into());
            }
        }
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(V::Array(rows.into_iter().map(|(_, r)| r).collect()))
    }
    fn walk(
        &mut self,
        dir: &Path,
        col: &mut Collection,
        parent: &str,
        depth: usize,
    ) -> Result<f64> {
        if depth > 48 {
            return Err("Postman 目录嵌套过深".into());
        }
        let resources = dir.join(".resources");
        let mut meta = V::Null;
        if valid_dir(&resources)? {
            for file in ["definition.yaml", "definition.yml"] {
                let p = resources.join(file);
                if p.exists() {
                    meta = self.read(&p)?;
                    break;
                }
            }
        }
        let label = name(
            &meta,
            dir.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Postman"),
        );
        let scope = match (depth, parent.is_empty()) {
            (0, _) => String::new(),
            (_, true) => label.clone(),
            _ => format!("{parent}/{label}"),
        };
        let mut vars = pairs(&meta["variables"]);
        if let Some(rows) = vars.as_array_mut() {
            for entry in rows {
                if entry["secret"] == true {
                    let key = txt(&entry["key"]);
                    entry["value"] = json!(format!("{{{{vault:{key}}}}}"));
                    self.batch
                        .notes
                        .push(format!("请在 WingApi Vault 中配置 {key}"));
                }
            }
        }
        let variables = postman_vars(&vars, &scope, &mut self.batch);
        let auth = auth(&credentials(&meta["auth"]), &scope, &mut self.batch);
        let mut hooks = Hooks::default();
        map_steps(
            &json!({"event":events(&meta)}),
            &scope,
            &mut hooks,
            &mut self.scripts,
            &mut self.batch,
        );
        if depth == 0 {
            col.name = label;
            col.auth = auth;
            col.variables = variables;
            col.hooks = hooks;
        } else if col
            .folders
            .insert(
                scope.clone(),
                Scope {
                    hooks,
                    auth,
                    variables,
                },
            )
            .is_some()
        {
            return Err(format!("Postman 文件夹重名：{scope}"));
        }
        let mut children = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let p = entry.map_err(|e| e.to_string())?.path();
            let file = p
                .file_name()
                .unwrap()
                .to_str()
                .ok_or("Postman 文件名必须是 UTF-8")?;
            if file.starts_with('.') || file.ends_with(".resources") {
                continue;
            }
            self.entries += 1;
            if self.entries > 100_000 {
                return Err("Postman 目录条目超过十万".into());
            }
            let start = self.batch.items.len();
            let index = if valid_dir(&p)? {
                self.walk(&p, col, &scope, depth + 1)?
            } else if let Some(base) = stem(file, ".request") {
                let v = self.read(&p)?;
                if !matches!(
                    v["$kind"].as_str(),
                    None | Some("http-request" | "graphql-request")
                ) {
                    self.batch
                        .notes
                        .push(format!("{file} 协议暂不支持，已跳过"));
                    continue;
                }
                let mut response = V::Null;
                for root in [&resources, dir] {
                    let ex = root.join(format!("{base}.resources"));
                    if valid_dir(&ex)? {
                        response = self.examples(&ex.join("examples"))?;
                        break;
                    }
                }
                let mut request = json!({"method":v["method"],"url":{"raw":v["url"],"query":pairs(&v["queryParams"]),"variable":pairs(&v["pathVariables"])},
                    "auth":credentials(&v["auth"]),"header":pairs(&v["headers"]),"body":body(&v["body"]),"description":v["description"]});
                if v["$kind"] == "graphql-request" {
                    request["method"] = json!("POST");
                    request["body"] = json!({"mode":"graphql","graphql":{"query":v["query"],"variables":v["variables"]}});
                }
                let node = json!({"id":v["id"],"name":name(&v,base),"event":events(&v),"request":request,"response":response});
                visit(
                    &V::Array(vec![node]),
                    col,
                    &scope,
                    file,
                    Source::Postman,
                    &mut self.scripts,
                    &mut self.batch,
                )?;
                let item = &mut self.batch.items[start];
                item.source_path = format!("{scope}/{file}");
                if let Some(follow) = v["settings"]["followRedirects"].as_bool() {
                    item.request.follow = follow
                }
                if v["settings"]
                    .as_object()
                    .is_some_and(|s| s.keys().any(|k| k != "followRedirects"))
                {
                    self.batch
                        .notes
                        .push(format!("{file} 仅导入跟随重定向设置，其他传输选项请核对"));
                }
                order(&v)
            } else {
                continue;
            };
            children.push((index, file.to_owned(), start..self.batch.items.len()));
        }
        // 每层仅排序范围，避免为排序保留所有原始 YAML 节点。
        children.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut sorted = Vec::new();
        for (_, _, range) in children {
            sorted.extend(
                self.batch.items[range]
                    .iter()
                    .map(|r| r.postman_order.unwrap()),
            );
        }
        let first = self.batch.items.len() - sorted.len();
        for (i, old) in sorted.into_iter().enumerate() {
            self.batch.items[old as usize].postman_order = Some((first + i) as u32);
        }
        self.batch.items[first..].sort_unstable_by_key(|r| r.postman_order);
        Ok(order(&meta))
    }
}
pub fn directory(root: &Path, include_steps: bool) -> Result<Batch> {
    if !valid_dir(root)? {
        return Err("请选择 Postman 集合目录".into());
    }
    let mut reader = Reader {
        bytes: 0,
        entries: 0,
        batch: Batch {
            source: "Postman Collection".into(),
            include_steps,
            ..Default::default()
        },
        scripts: ImportContext {
            offset: 0,
            modules: BTreeMap::new(),
            sources: BTreeMap::new(),
            expanded: 0,
        },
    };
    let mut col = Collection::new("");
    col.postman = true;
    reader.walk(root, &mut col, "", 0)?;
    if reader.batch.items.is_empty() {
        return Err("未找到支持的 *.request.yaml 请求".into());
    }
    reader.batch.collection = Some(col);
    Ok(reader.batch)
}
