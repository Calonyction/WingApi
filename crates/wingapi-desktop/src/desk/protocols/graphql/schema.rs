//! 内省和本地导入共用字段索引。只把合法字段名插入编辑器。
use super::*;

pub(super) const INTROSPECTION: &str = r#"query WingApiSchema {
  __schema {
    queryType { name }
    mutationType { name }
    types {
      name
      fields(includeDeprecated: true) {
        name
        args { name type { ...TypeRef } }
        type { ...TypeRef }
      }
    }
  }
}
fragment TypeRef on __Type {
  kind name ofType { kind name ofType { kind name ofType {
    kind name ofType { kind name ofType { kind name ofType { kind name } } }
  } } }
}"#;

fn signature(ty: &Value) -> String {
    match ty["kind"].as_str() {
        Some("LIST") => format!("[{}]", signature(&ty["ofType"])),
        Some("NON_NULL") => format!("{}!", signature(&ty["ofType"])),
        _ => ty["name"].as_str().unwrap_or("?").into(),
    }
}

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.as_bytes()[0].is_ascii_digit()
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

struct Entry {
    name: String,
    label: String,
    root: bool,
}

#[derive(Default)]
pub(super) struct Schema {
    entries: Vec<Entry>,
    filter: String,
}

impl Schema {
    pub fn parse(value: &Value) -> Result<Self> {
        let schema = value
            .pointer("/data/__schema")
            .or_else(|| value.get("__schema"))
            .unwrap_or(value);
        let mut entries = vec![];
        // 一个类型名会出现在每个字段中，限制展开后的索引大小。
        let mut remaining = 32 * 1024 * 1024usize;
        for ty in schema["types"]
            .as_array()
            .ok_or(tr("缺少 Schema 类型列表"))?
        {
            let Some(owner) = ty["name"].as_str() else {
                continue;
            };
            if owner.starts_with("__") || !valid_name(owner) {
                continue;
            }
            let kind = if schema["queryType"]["name"] == owner {
                "query · "
            } else if schema["mutationType"]["name"] == owner {
                "mutation · "
            } else {
                ""
            };
            for field in ty["fields"].as_array().into_iter().flatten() {
                let Some(name) = field["name"].as_str().filter(|n| valid_name(n)) else {
                    continue;
                };
                let args = field["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|arg| {
                        Some(format!(
                            "{}: {}",
                            arg["name"].as_str()?,
                            signature(&arg["type"])
                        ))
                    })
                    .collect::<Vec<_>>();
                let params = if args.is_empty() {
                    String::new()
                } else {
                    format!("({})", args.join(", "))
                };
                let label = format!(
                    "{kind}{owner}.{name}{params}: {}",
                    signature(&field["type"])
                );
                remaining = remaining
                    .checked_sub(label.len() + name.len() + size_of::<Entry>())
                    .ok_or(tr("Schema 字段索引超过 32 MiB"))?;
                entries.push(Entry {
                    name: name.into(),
                    label,
                    root: !kind.is_empty(),
                });
            }
        }
        if entries.is_empty() {
            return Err(tr("Schema 中没有可用字段").into());
        }
        entries.sort_unstable_by_key(|entry| !entry.root);
        Ok(Self {
            entries,
            filter: String::new(),
        })
    }

    pub fn render(&mut self, ui: &mut Ui<'_>, input: &cpui::Response, query: &str) {
        if self.entries.is_empty() {
            ui.text(tr("导入内省 JSON，或向当前地址请求 Schema。"))
                .muted()
                .w_fill();
            return;
        }
        let range = ui
            .text_selection(input)
            .map_or(query.len()..query.len(), |s| s.range());
        let (range, prefix) = completion(query, range);
        ui.text_input(&mut self.filter)
            .w_fill()
            .small()
            .aria_label(tr("搜索字段"))
            .placeholder(tr("搜索类型或字段，点击补全"));
        let search = self.filter.to_ascii_lowercase();
        let matches: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| {
                if search.is_empty() {
                    entry.name.starts_with(prefix)
                } else {
                    entry.label.to_ascii_lowercase().contains(&search)
                }
            })
            .collect();
        if matches.is_empty() {
            ui.text(tr("没有匹配的字段")).muted();
        }
        ui.list(matches.len()).fill().row_height(32).show(|ui, i| {
            let entry = matches[i];
            ui.row().fill().items_center().gap(4).children(|ui| {
                if ui
                    .button("+")
                    .small()
                    .aria_label(translated!("补全 {}", "Insert {}", entry.name))
                    .clicked()
                {
                    ui.replace_text(input, range.clone(), &entry.name);
                    ui.focus(input);
                }
                ui.text(&entry.label)
                    .mono()
                    .text_sm()
                    .w_fill()
                    .truncate()
                    .tooltip(&entry.label);
            });
        });
    }
}

fn completion(query: &str, mut range: std::ops::Range<usize>) -> (std::ops::Range<usize>, &str) {
    if !range.is_empty() {
        return (range, "");
    }
    let before = &query[..range.start];
    range.start = before
        .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
        .len();
    let prefix = &query[range.clone()];
    (range, prefix)
}

#[test]
fn imported_schema_indexes_arguments_and_nested_types() {
    let schema = json!({"__schema":{"mutationType":{"name":"Write"},"types":[
        {"name":"User","fields":[{"name":"name","type":{"name":"String"}}]},
        {"name":"Write","fields":[
            {"name":"delete","args":[{"name":"id","type":{"kind":"NON_NULL","ofType":{"name":"ID"}}}],
            "type":{"kind":"LIST","ofType":{"name":"User"}}},
            {"name":"bad { name }"}
        ]}
    ]}});
    let entries = Schema::parse(&schema).unwrap().entries;
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].label, "mutation · Write.delete(id: ID!): [User]");
    assert!(Schema::parse(&json!({"types":[]})).is_err());
    let query = "# 中文\nquery { na";
    let end = query.len();
    assert_eq!(completion(query, end..end), (end - 2..end, "na"));
}
