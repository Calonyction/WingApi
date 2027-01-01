//! 比较加载后的业务值，只在原文上修改有变化的节点。缺省值不参与补写。
use super::*;
use oneyaml::{Document, Patch, PatchOp};
use serde_json::Value;

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

// 旧步骤省略 id 时，每次反序列化都会分配不同的临时 ID，不能把它当作用户编辑。
fn step_ids(doc: &Document, scope: &str, hooks: &mut Hooks, next: &Hooks) {
    for (phase, old, new) in [
        ("before", &mut hooks.before, &next.before),
        ("after", &mut hooks.after, &next.after),
    ] {
        for (i, (step, target)) in old.iter_mut().zip(new).enumerate() {
            if step.id != target.id
                && target.id.starts_with("step_")
                && doc
                    .get_pointer(&format!("{scope}/hooks/{phase}/{i}/id"))
                    .is_err()
            {
                step.id.clone_from(&target.id);
            }
        }
    }
}

pub(super) fn manifest(raw: &str, next: &Manifest) -> Result<String> {
    edit(raw, next, |m, doc| {
        step_ids(doc, "", &mut m.hooks, &next.hooks);
        for (i, c) in m.services.iter_mut().enumerate() {
            if c.name.is_empty() {
                c.name.clone_from(&c.id);
            }
            if let Some(target) = next.services.get(i) {
                step_ids(doc, &format!("/services/{i}"), &mut c.hooks, &target.hooks);
                for (key, folder) in &mut c.folders {
                    if let Some(other) = target.folders.get(key) {
                        step_ids(
                            doc,
                            &format!("/services/{i}/folders/{}", escape(key)),
                            &mut folder.hooks,
                            &other.hooks,
                        );
                    }
                }
            }
        }
    })
}

pub(super) fn item(ws: &Workspace, raw: &str, next: &Item) -> Result<String> {
    edit(raw, next, |item, doc| {
        step_ids(doc, "", &mut item.hooks, &next.hooks);
        if item.name.is_empty() {
            item.name.clone_from(&item.id);
        }
        if item.kind == "Case"
            && !item.snapshot
            && item.service.is_empty()
            && let Ok(parent) = ws.find(&item.operation_ref)
        {
            item.service.clone_from(&parent.service);
        }
    })
}

fn edit<T: DeserializeOwned + Serialize + PartialEq>(
    raw: &str,
    next: &T,
    normalize: impl Fn(&mut T, &Document),
) -> Result<String> {
    let read = |text: &str, doc: &Document| {
        let mut value = serde_yaml_ng::from_str::<T>(text).map_err(|e| e.to_string())?;
        normalize(&mut value, doc);
        Ok::<_, String>(value)
    };
    let mut doc = Document::parse(raw).map_err(|e| format!("无法保留 YAML 原格式：{e}"))?;
    let old = read(raw, &doc)?;
    if old == *next {
        return Ok(raw.to_owned());
    }
    let mut ops = Vec::new();
    let before = serde_json::to_value(old).map_err(|e| e.to_string())?;
    let after = serde_json::to_value(next).map_err(|e| e.to_string())?;
    changes(&doc, "", &before, &after, &mut ops)?;
    doc.apply_patch(&Patch::new(ops))
        .map_err(|e| format!("无法局部修改 YAML：{e}"))?;
    let text = doc.to_string();
    // 锚点联动或解析器对标量的解释不一致时，拒绝覆盖原文件。
    if read(&text, &doc)? != *next {
        return Err("局部修改后 YAML 内容与预期不一致，未保存".into());
    }
    Ok(text)
}

fn node(value: Value) -> Result<oneyaml::Value> {
    oneyaml::Value::try_from(value).map_err(|e| e.to_string())
}

// 例如原文省略整个 request 时，只补入用户设置的 path，跳过默认方法、超时等。
fn added(old: Option<&Value>, new: &Value) -> Value {
    if let (Some(Value::Object(a)), Value::Object(b)) = (old, new) {
        Value::Object(
            b.iter()
                .filter(|(k, v)| a.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), added(a.get(k), v)))
                .collect(),
        )
    } else {
        new.clone()
    }
}

fn changes(
    doc: &Document,
    path: &str,
    old: &Value,
    new: &Value,
    ops: &mut Vec<PatchOp>,
) -> Result<()> {
    if old == new {
        return Ok(());
    }
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            let child = |key: &str| format!("{path}/{}", escape(key));
            for key in a.keys().filter(|k| !b.contains_key(*k)) {
                ops.push(PatchOp::remove(child(key)));
            }
            for (key, value) in b {
                if a.get(key) == Some(value) {
                    continue;
                }
                let field = child(key);
                if let Some(prev) = a.get(key)
                    && doc.get_pointer(&field).is_ok()
                {
                    changes(doc, &field, prev, value, ops)?;
                } else {
                    let value = added(a.get(key), value);
                    ops.push(PatchOp::add(field, node(value)?));
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            // 插入或删除时保留相同的尾部，避免改写后续条目的注释和排版。
            let tail = a
                .iter()
                .rev()
                .zip(b.iter().rev())
                .take_while(|(x, y)| x == y)
                .count();
            let (a, b) = (&a[..a.len() - tail], &b[..b.len() - tail]);
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                changes(doc, &format!("{path}/{i}"), x, y, ops)?;
            }
            for i in (b.len()..a.len()).rev() {
                ops.push(PatchOp::remove(format!("{path}/{i}")));
            }
            for (i, value) in b.iter().enumerate().skip(a.len()) {
                ops.push(PatchOp::add(format!("{path}/{i}"), node(value.clone())?));
            }
        }
        _ => ops.push(PatchOp::replace(path, node(new.clone())?)),
    }
    Ok(())
}
