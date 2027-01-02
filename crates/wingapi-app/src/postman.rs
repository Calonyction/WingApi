//! Postman 集合按原始顺序串行执行。运行期间只保留当前响应、变量和汇总。
mod data;
pub(crate) use data::read_rows;
pub mod packages;
pub mod vault;
use crate::{
    api::*,
    cancellation,
    scripts::{Permissions, origin},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use wingapi_workspace::project::Catalog;

pub(crate) const DYNAMIC: &[&str] = &[
    "$randomEmail",
    "$randomExampleEmail",
    "$randomFirstName",
    "$randomLastName",
    "$randomFullName",
    "$randomUserName",
    "$randomWord",
    "$randomBoolean",
    "$randomAlphaNumeric",
    "$randomHexColor",
    "$randomIP",
    "$randomPhoneNumber",
    "$randomUrl",
    "$randomDomainName",
    "$randomCity",
    "$randomCountry",
    "$randomColor",
    "$randomPrice",
    "$randomCompanyName",
    "$randomStreetAddress",
    "$randomPostCode",
    "$randomPassword",
];
pub(crate) fn generate(key: &str) -> Option<String> {
    if !DYNAMIC.contains(&key) {
        return None;
    }
    let seed = id("v");
    let hex = &seed[2..];
    let n = u32::from_str_radix(&hex[..8], 16).ok()? as usize;
    let first = ["Morgan", "Lin", "Alex", "Ravi"][n % 4];
    let last = ["Liu", "Miller", "Roy", "Chen"][(n >> 2) % 4];
    let user = format!("user{}", &hex[..10]);
    Some(match key {
        "$randomEmail" | "$randomExampleEmail" => format!("{user}@example.org"),
        "$randomFirstName" => first.into(),
        "$randomLastName" => last.into(),
        "$randomFullName" => format!("{first} {last}"),
        "$randomUserName" => user,
        "$randomWord" => ["forest", "maple", "light", "ocean"][n % 4].into(),
        "$randomBoolean" => (n % 2 == 1).to_string(),
        "$randomAlphaNumeric" => hex[..1].into(),
        "$randomHexColor" => format!("#{}", &hex[..6]),
        "$randomIP" => format!("192.0.2.{}", 1 + n % 254),
        "$randomPhoneNumber" => format!("+120255501{:02}", n % 100),
        "$randomUrl" => format!("https://example.org/{user}"),
        "$randomDomainName" => format!("{user}.example.org"),
        "$randomCity" => ["Berlin", "Oslo", "Lima", "Tokyo"][n % 4].into(),
        "$randomCountry" => ["Japan", "China", "Italy", "India"][n % 4].into(),
        "$randomColor" => ["red", "blue", "green", "orange"][n % 4].into(),
        "$randomPrice" => format!("{}.{:02}", 1 + n % 999, n % 100),
        "$randomCompanyName" => format!("{last} Labs"),
        "$randomStreetAddress" => format!("{} Example Street", n % 999),
        "$randomPostCode" => format!("{:05}", n % 100000),
        "$randomPassword" => hex[..20].into(),
        _ => return None,
    })
}

/// 读取显式指定的批量测试数据，保持现有 CSV / JSON 行校验规则。
pub fn batch_data(path: &std::path::Path) -> Result<Value> {
    let rows = read_rows(path, 2000)?;
    Ok(Value::Array(rows.into_iter().map(|row| {
        Value::Object(row.into_iter().map(|(k, v)| (k, Value::String(v))).collect())
    }).collect()))
}

pub struct Suite {
    manifest: Manifest,
    items: Catalog,
    order: Vec<usize>,
    files: Vec<Option<document_source::Document>>,
}
impl Suite {
    pub fn new(ws: &Workspace, collection: &str) -> Result<Arc<Self>> {
        let manifest = &ws.manifest;
        let items = &ws.items;
        let col = manifest.collection(collection).ok_or("集合不存在")?;
        let mut order: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == "Operation" && !r.deleted && r.service == col.id)
            .map(|(i, _)| i)
            .collect();
        if order.is_empty() {
            return Err("该集合没有可执行的请求".into());
        }
        order.sort_by_key(|i| items[*i].postman_order.unwrap_or(u32::MAX));
        let files = order
            .iter()
            .map(|i| ws.deferred_request(&items[*i].id))
            .collect::<Result<Vec<_>>>()?;
        Ok(Arc::new(Self {
            manifest: manifest.clone(),
            items: items.clone(),
            order,
            files,
        }))
    }
    fn find(&self, key: &str) -> Result<usize> {
        if key.is_empty() {
            return Err("缺少请求 ID".into());
        }
        for by_id in [true, false] {
            let mut iter = self.order.iter().enumerate().filter(|(_, i)| {
                let r = &self.items[**i];
                if by_id {
                    r.id == key || r.postman_id == key
                } else {
                    r.name == key
                }
            });
            if let Some((pos, _)) = iter.next() {
                if iter.next().is_some() {
                    return Err("目标请求有重名或重复 ID".into());
                }
                return Ok(pos);
            }
        }
        Err("未找到同一集合中指定的请求，请核对原始 ID 或名称".into())
    }
    fn item(&self, index: usize) -> Result<std::borrow::Cow<'_, Item>> {
        let info = &self.items[self.order[index]];
        let Some(doc) = &self.files[index] else {
            return Ok(std::borrow::Cow::Borrowed(info));
        };
        let it = doc.read()?;
        if it.id != info.id || it.service != info.service || it.kind != "Operation" || it.deleted {
            return Err("集合内容已变化，请重新打开项目".into());
        }
        Ok(std::borrow::Cow::Owned(it))
    }
}

pub struct Nested {
    suite: Arc<Suite>,
    context: Context,
    current: String,
}
impl Nested {
    pub fn new(suite: Arc<Suite>, context: &Context, item: &Item) -> Arc<Self> {
        Arc::new(Self {
            suite,
            context: context.clone(),
            current: item.id.clone(),
        })
    }
    pub(crate) fn execute(
        &self,
        key: &str,
        variables: Vars,
        grants: &Permissions,
    ) -> Result<Value> {
        let item = self.suite.item(self.suite.find(key)?)?;
        if item.id == self.current {
            return Err("禁止递归调用当前请求".into());
        }
        let mut ctx = self.context.clone();
        ctx.runtime.extend(variables);
        let mut p = grants.clone();
        p.nested = None;
        let mut plan = prepare_with_permissions(&self.suite.manifest, &item, &ctx, true, p)?;
        if plan.skipped() {
            return Ok(Value::Null);
        }
        restrict(&mut plan, &grants.origins, 5000)?;
        let (_keep, t) = cancellation();
        let (r, _) = execute_run(plan, t, false, None, |_| {})?;
        if !r.failures.is_empty() {
            return Err("被引用请求的断言或脚本失败".into());
        }
        Ok(
            json!({"code":r.status,"headers":r.headers,"body":r.body,"binary":r.binary,"incomplete":r.truncated,"responseTime":r.elapsed_ms,"size":r.bytes}),
        )
    }
}
fn restrict(plan: &mut Plan, allowed: &[String], timeout: u64) -> Result<()> {
    let target = origin(&plan.http.path, false)?;
    if !allowed
        .iter()
        .any(|s| origin(s, true).is_ok_and(|o| o == target))
    {
        return Err("目标来源未授权，请逐个填写允许的 HTTP 来源".into());
    }
    plan.http.follow = false;
    let limit = timeout.max(1);
    if plan.http.timeout_ms == 0 || plan.http.timeout_ms > limit {
        plan.http.timeout_ms = limit;
    }
    Ok(())
}

#[derive(Default, Clone)]
pub struct Stop(Arc<Mutex<(bool, Option<crate::Cancel>)>>);
impl Stop {
    pub fn stop(&self) {
        let mut state = self.0.lock().unwrap();
        state.0 = true;
        if let Some(c) = state.1.take() {
            c.stop()
        }
    }
    fn check(&self) -> Result<()> {
        if self.0.lock().unwrap().0 {
            Err("集合运行已取消".into())
        } else {
            Ok(())
        }
    }
}
#[derive(Default)]
pub struct Options {
    pub file: Option<PathBuf>,
    pub scripts: bool,
    pub cookies: bool,
    pub grants: Permissions,
    pub stop: Stop,
}
#[derive(Default, serde::Serialize)]
pub struct Summary {
    pub iterations: usize,
    pub sent: usize,
    pub skipped: usize,
    pub failed: usize,
    pub elapsed_ms: u128,
}
pub fn run(suite: Arc<Suite>, mut ctx: Context, mut options: Options) -> Result<Summary> {
    let mut result = Summary::default();
    let start = Instant::now();
    let timeout = Duration::from_secs(300);
    if options.grants.origins.is_empty() {
        return Err("请指定允许运行的 HTTP 来源".into());
    }
    for o in &options.grants.origins {
        origin(o, true)?;
    }
    let base = ctx.data.clone();
    data::iterations(options.file.as_deref(), |index, count, row| {
        ctx.data.clone_from(&base);
        ctx.data.extend(row);
        options.grants.iteration = index;
        options.grants.count = count;
        let mut pos = 0;
        let mut jumps = 0;
        // 每行测试数据独立登录，不沿用桌面或上一轮的会话。
        let cookies = options.cookies.then(session::Jar::default);
        while pos < suite.order.len() {
            options.stop.check()?;
            if start.elapsed() >= timeout || jumps > 1000 || result.sent + result.skipped >= 100_000
            {
                return Err("集合运行超过 5 分钟、1000 次跳转或十万步上限".into());
            }
            let item = suite.item(pos)?;
            let mut grants = options.grants.clone();
            if options.scripts {
                let steps = crate::hooks::pipeline(&suite.manifest, &item);
                if steps
                    .before
                    .iter()
                    .chain(&steps.after)
                    .any(|s| s.kind == "script" && s.value.contains("runRequest"))
                {
                    grants.nested = Some(Nested::new(suite.clone(), &ctx, &item));
                }
            }
            let mut plan =
                prepare_with_permissions(&suite.manifest, &item, &ctx, options.scripts, grants)
                    .map_err(|e| format!("第 {} 轮 · {} · {e}", index + 1, item.name))?;
            if !plan.skipped() {
                restrict(
                    &mut plan,
                    &options.grants.origins,
                    timeout.saturating_sub(start.elapsed()).as_millis() as u64,
                )?;
            }
            if let Some(jar) = &cookies {
                plan.attach(session::Session {
                    cookies: Some(jar.clone()),
                    ..Default::default()
                });
            }
            let (cancel, token) = cancellation();
            {
                let mut state = options.stop.0.lock().unwrap();
                if state.0 {
                    return Err("集合运行已取消".into());
                }
                state.1 = Some(cancel);
            }
            let (res, mut report) = execute_run(plan, token, false, None, |_| {})?;
            options.stop.0.lock().unwrap().1 = None;
            if report.skipped {
                result.skipped += 1
            } else {
                result.sent += 1;
                if !res.failures.is_empty() || res.status >= 400 && !report.expected_status {
                    result.failed += 1;
                }
            }
            report.commit(&mut ctx.local, &suite.manifest)?;
            for (key, value) in report.temporary {
                if let Some(v) = value {
                    ctx.runtime.insert(key, v);
                } else {
                    ctx.runtime.remove(&key);
                }
            }
            pos = match report.next {
                Some(key) if key.is_empty() => break,
                Some(key) => {
                    jumps += 1;
                    suite.find(&key)?
                }
                None => pos + 1,
            };
        }
        result.iterations += 1;
        Ok(())
    })?;
    result.elapsed_ms = start.elapsed().as_millis();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indexed_suite_keeps_postman_order_and_loads_body_on_demand() {
        let dir = std::env::temp_dir().join(id("wingapi_index_run"));
        let mut ws = Workspace::create(&dir, "test").unwrap();
        let raw = json!({"info":{"name":"demo"},"item":[
            {"id":"first-id","name":"A","request":{"method":"POST","url":"https://example.org","body":{"mode":"raw","raw":"test-body"}}},
            {"id":"second-id","name":"B","request":"https://example.org/b"}
        ]});
        ws.import(import(&raw.to_string()).unwrap()).unwrap();
        let cache = dir.join("cache");
        ws.write_index(&cache).unwrap();
        let indexed = Workspace::open_indexed(&dir, &cache).unwrap();
        let suite = Suite::new(&indexed, "demo").unwrap();
        assert_eq!(suite.find("second-id").unwrap(), 1);
        assert_eq!(suite.item(0).unwrap().request.body, "test-body");
        assert_eq!(suite.find("A").unwrap(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn postman_large_wrapped_collection_and_dynamic_values() {
        let raw = json!({"collection":{"info":{"name":"Demo"},"item":[
            {"name":"a","request":{"method":"POST","url":"https://example.org","body":{"mode":"raw","raw":"a".repeat(530000)}}},
            {"name":"dir","item":[{"name":"b","request":"https://example.org/{{ $randomWord }}"}]}
        ]}});
        let b = import(&raw.to_string()).unwrap();
        assert_eq!(b.items[1].source_path, "item[1].item[0]");
        let plan = prepare(&Manifest::new("demo"), &b.items[1], &Context::default()).unwrap();
        assert!(!plan.http.path.contains('{'));
        assert!(plan.http.path.starts_with("https://example.org/"));
    }
    #[test]
    fn postman_bad_data_is_rejected_before_any_row_runs() {
        let p = std::env::temp_dir()
            .join(id("wingapi_data"))
            .with_extension("csv");
        std::fs::write(&p, "key,price\nfirst,30\nbad\n").unwrap();
        assert!(data::iterations(Some(&p), |_, _, _| panic!("不得提前执行")).is_err());
        std::fs::remove_file(p).unwrap();
    }
}
