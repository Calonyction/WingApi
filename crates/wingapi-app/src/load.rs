//! 单接口复用静态模板，场景按轮隔离变量，在同一个调度器内限制所有步骤的总速率。
use crate::api::{self, Context, Http, Item, Manifest, Response, Result};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    task::JoinSet,
    time::{Instant, sleep_until, timeout},
};

const SECOND: Duration = Duration::from_secs(1);
pub const MAX_RPS: u64 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub concurrency: usize,
    pub rps: u64,
    pub duration: u64,
    pub warmup: u64,
    pub timeout_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            concurrency: 2,
            rps: 10,
            duration: 10,
            warmup: 0,
            timeout_ms: 3000,
        }
    }
}

impl Config {
    pub fn validate(self) -> Result<()> {
        if !(1..=32).contains(&self.concurrency)
            || self.rps > MAX_RPS
            || !(1..=60).contains(&self.duration)
            || self.warmup > 10
            || !(1..=30000).contains(&self.timeout_ms)
        {
            return Err(
                "并发 1–32，RPS 0–100，时长 1–60 秒，预热 0–10 秒，超时 1–30000 毫秒".into(),
            );
        }
        Ok(())
    }
    fn rate(self) -> u64 {
        if self.rps == 0 { MAX_RPS } else { self.rps }
    }
}

mod profile;
mod stats;
use crate::api::session::Jar;
pub use profile::{Profile, Stage};
pub use stats::Run;
use stats::Stats;
use wingapi_http::client;

pub struct Plan {
    steps: Vec<Item>,
    origin: String,
    profile: Profile,
    dynamic: Option<(Manifest, Context)>,
    templates: Vec<Option<Http>>,
}

fn production(name: &str) -> bool {
    name.to_lowercase().split(['-', '_', ' ', '.']).any(|part| {
        matches!(part, "prod" | "production" | "live")
            || part.contains("生产")
            || part.contains("线上")
    })
}

fn check_http(h: &Http, origin: &str) -> Result<()> {
    if !matches!(h.method.as_str(), "GET" | "HEAD" | "POST")
        || h.has_files()
        || h.mode == "multipart"
        || h.body.len() > client::LIMIT
    {
        return Err("仅支持 GET、HEAD 或明确授权的 POST，禁止上传及超过 1 MiB 的正文".into());
    }
    if h.path.len() > 16384
        || h.headers.len() > 128
        || h.headers
            .iter()
            .map(|f| f.name.len() + f.value.len())
            .sum::<usize>()
            > 65536
    {
        return Err("压测 URL 或请求头过大".into());
    }
    if crate::scripts::origin(&h.path, false)? != origin {
        return Err("实际压测来源不匹配".into());
    }
    Ok(())
}
impl Plan {
    pub fn new(m: &Manifest, item: &Item, ctx: &Context, config: Config) -> Result<Self> {
        Self::batch(
            m,
            vec![item.clone()],
            ctx,
            Profile {
                config,
                ..Default::default()
            },
        )
    }
    pub fn batch(m: &Manifest, steps: Vec<Item>, ctx: &Context, profile: Profile) -> Result<Self> {
        profile.validate()?;
        if steps.is_empty() || steps.len() > 100 || production(&ctx.environment) {
            return Err("请选择非生产测试环境及 1–100 个明确的步骤".into());
        }
        let mut templates = Vec::new();
        let mut origin = String::new();
        let mut example = ctx.clone();
        if let Some(row) = profile.rows.first() {
            example.data.extend(row.clone())
        }
        let mut extracted = false;
        for (i, item) in steps.iter().enumerate() {
            let hooks = crate::hooks::pipeline(m, item);
            let h = &item.request;
            if item.deleted
                || !matches!(h.method.as_str(), "GET" | "HEAD" | "POST")
                || h.has_files()
                || h.mode == "multipart"
                || !hooks.before.is_empty()
                || hooks.after.iter().any(|s| {
                    !matches!(s.kind.as_str(), "extract" | "assert")
                        || s.kind == "extract"
                            && !matches!(s.scope.as_str(), "global" | "env" | "collection")
                })
            {
                return Err(format!(
                    "步骤 {} 不兼容压测，仅支持 GET、HEAD、授权 POST、声明式断言与非临时变量提取，禁止脚本、前置和上传",
                    i + 1
                ));
            }
            let target = api::request_origin(m, item, &example)
                .ok_or_else(|| format!("步骤 {} 无法确定目标来源", i + 1))?;
            if i == 0 {
                origin = target.clone()
            }
            if origin != target
                || production(
                    url::Url::parse(&target)
                        .map_err(|_| "地址无效")?
                        .host_str()
                        .unwrap_or_default(),
                )
            {
                return Err(format!("步骤 {} 需要同一非生产来源", i + 1));
            }
            // 依赖前一步提取的变量只能在执行时解析。每次发送前复核来源。
            let template = if extracted {
                None
            } else {
                let plan = api::prepare_run(m, item, &example, false)
                    .map_err(|_| format!("步骤 {} 无法组装，请核对变量及断言", i + 1))?;
                check_http(&plan.http, &origin)?;
                (hooks.after.is_empty() && profile.rows.is_empty()).then_some(plan.http)
            };
            templates.push(template);
            extracted |= hooks.after.iter().any(|s| s.kind == "extract");
        }
        let dynamic = templates
            .iter()
            .any(Option::is_none)
            .then(|| (m.clone(), ctx.clone()));
        Ok(Self {
            steps,
            origin,
            profile,
            dynamic,
            templates,
        })
    }
    pub fn authorize(&self, origin: &str, post: bool) -> Result<()> {
        if crate::scripts::origin(origin, true)? != self.origin
            || (!post && self.steps.iter().any(|it| it.request.method == "POST"))
        {
            return Err("请核对压测目标来源，POST 还需单独授权".into());
        }
        Ok(())
    }
    pub fn preview(&self) -> Value {
        let p = &self.profile;
        let c = p.config;
        let max = p
            .schedule()
            .iter()
            .map(|s| s.duration * if s.rps == 0 { MAX_RPS } else { s.rps })
            .sum::<u64>()
            + c.rate() * c.warmup;
        let steps = self.steps.iter().zip(&self.templates).map(|(it,t)| {
            json!({"id":it.id,"method":it.request.method,"assertions":it.assert.len(),"dynamic":t.is_none()})
        }).collect::<Vec<_>>();
        json!({"method":self.steps[0].request.method,"id":self.steps[0].id,"steps":steps,"requiresPost":self.steps.iter().any(|i|i.request.method=="POST"),
          "origin":self.origin,"config":c,"stages":p.stages,"interval":p.interval,"thresholds":p.thresholds,"cookies":p.cookies,
          "dataRows":p.rows.len(),"maxRequests":max,"assertions":self.steps.iter().map(|i|i.assert.len()).sum::<usize>(),"redirects":false,"redacted":true})
    }
    pub fn start(self, origin: &str, post: bool) -> Result<Run> {
        self.authorize(origin, post)?;
        Run::start(self)
    }
}

#[derive(Default)]
struct User {
    index: usize,
    ctx: Option<Context>,
    cookies: Option<Jar>,
}
struct Sample {
    status: u16,
    micros: u64,
    error: Option<&'static str>,
}

impl Plan {
    async fn drive(mut self, shared: &Mutex<Stats>) -> &'static str {
        let cfg = self.profile.config;
        let Ok(client) = client::load_client(&self.origin, cfg.concurrency) else {
            return "clientError";
        };
        let mut templates = Vec::new();
        for template in self.templates.drain(..) {
            let Ok(request) = template
                .map(|h| {
                    client::load_request(&client, h)
                        .and_then(|r| r.build().map_err(|_| "无法构建请求".into()))
                })
                .transpose()
            else {
                return "clientError";
            };
            templates.push(request);
        }
        let plan = Arc::new(self);
        let mut consecutive = 0;
        let mut recent = VecDeque::new();
        for (warm, secs) in [(true, cfg.warmup), (false, cfg.duration)] {
            if secs == 0 {
                continue;
            }
            let stages = if warm {
                vec![Stage {
                    rps: cfg.rps,
                    duration: secs,
                }]
            } else {
                plan.profile.schedule()
            };
            let start = Instant::now();
            let end = start + SECOND * secs as u32;
            {
                let mut s = shared.lock().unwrap();
                s.state = if warm { "warmup" } else { "running" };
                s.start = Some(start);
            }
            let mut active = JoinSet::<(User, Sample, usize, u64)>::new();
            let mut ready = VecDeque::new();
            let mut next = start;
            let mut slot = 0;
            let mut stage = 0;
            let mut base = start;
            let mut iteration = 0;
            while next < end || !active.is_empty() {
                let can_send = next < end && (cfg.rps != 0 || active.len() < cfg.concurrency);
                let result = tokio::select! {
                    biased;
                    sample=active.join_next(), if !active.is_empty()=>sample,
                    _=sleep_until(next), if can_send=>None,
                };
                if let Some(done) = result {
                    let Ok((mut user, sample, phase, second)) = done else {
                        return "workerError";
                    };
                    let mut s = shared.lock().unwrap();
                    s.active -= 1;
                    consecutive = if sample.error.is_some() {
                        consecutive + 1
                    } else {
                        0
                    };
                    if warm {
                        s.warmup_failed += u64::from(sample.error.is_some())
                    } else {
                        s.record(&sample, phase, second, user.index)
                    }
                    if sample.status == 429 {
                        return "rateLimited";
                    }
                    if consecutive >= 10 {
                        return "consecutiveFailures";
                    }
                    if sample.error.is_none() && user.index + 1 < plan.steps.len() {
                        user.index += 1;
                        ready.push_back(user);
                    } else if !warm {
                        s.iterations += 1;
                        s.failed_iterations += u64::from(sample.error.is_some());
                    }
                    continue;
                }
                let now = Instant::now();
                let second = now.duration_since(start).as_secs();
                let phase = stage;
                if cfg.rps > 0 {
                    // 绝对时间槽跨阶段连续调度，过期槽位只计为未发出，不在下一阶段补发。
                    let st = stages[stage];
                    let count = st.duration * st.rps;
                    let current =
                        ((now - base).as_nanos() as u64 * st.rps / 1_000_000_000).min(count);
                    let skipped = current.saturating_sub(slot);
                    if skipped > 0 && !warm {
                        shared.lock().unwrap().dropped[stage] += skipped
                    }
                    slot = current.max(slot) + 1;
                    if slot >= count {
                        base += SECOND * st.duration as u32;
                        stage += 1;
                        next = base;
                        slot = 0;
                    } else {
                        next = base + Duration::from_nanos((slot * 1_000_000_000).div_ceil(st.rps))
                    }
                    if current == count {
                        continue;
                    }
                }
                if now >= end {
                    next = end;
                    continue;
                }
                if active.len() >= cfg.concurrency {
                    if !warm {
                        shared.lock().unwrap().dropped[phase] += 1
                    }
                    continue;
                }
                if cfg.rps == 0 {
                    if recent.len() == MAX_RPS as usize {
                        let due = *recent.front().unwrap() + SECOND;
                        if now < due {
                            next = due;
                            continue;
                        }
                        recent.pop_front();
                    }
                    recent.push_back(now);
                    next = now;
                }
                let user = ready.pop_front().unwrap_or_else(|| {
                    let ctx = plan.dynamic.as_ref().map(|(_, base)| {
                        let mut ctx = base.clone();
                        let rows = &plan.profile.rows;
                        if !rows.is_empty() {
                            ctx.data.extend(rows[iteration % rows.len()].clone())
                        }
                        ctx
                    });
                    iteration += 1;
                    User {
                        ctx,
                        cookies: plan.profile.cookies.then(Jar::default),
                        index: 0,
                    }
                });
                let (mut req, hook) = if let Some(t) = &templates[user.index] {
                    let Some(r) = t.try_clone() else {
                        return "clientError";
                    };
                    (r, None)
                } else {
                    let (m, _) = plan.dynamic.as_ref().unwrap();
                    let Ok(p) = api::prepare_run(
                        m,
                        &plan.steps[user.index],
                        user.ctx.as_ref().unwrap(),
                        false,
                    ) else {
                        return "prepareError";
                    };
                    if check_http(&p.http, &plan.origin).is_err() {
                        return "targetDenied";
                    }
                    let Ok(r) = client::load_request(&client, p.http) else {
                        return "clientError";
                    };
                    let Ok(r) = r.build() else {
                        return "clientError";
                    };
                    (r, p.run)
                };
                if let Some(jar) = &user.cookies
                    && !req.headers().contains_key("cookie")
                    && let Some(raw) = jar.header(req.url())
                {
                    let Ok(h) = raw.parse() else {
                        return "clientError";
                    };
                    req.headers_mut().insert("cookie", h);
                }
                {
                    let mut s = shared.lock().unwrap();
                    if warm {
                        s.warmup_sent += 1
                    } else {
                        s.sent[phase] += 1
                    }
                    s.active += 1;
                }
                let client = client.clone();
                let plan = plan.clone();
                active.spawn(async move {
                    let mut user = user;
                    let sample = plan.measure(&client, req, &mut user, hook).await;
                    (user, sample, phase, second)
                });
            }
            if !warm {
                shared.lock().unwrap().incomplete = ready.len()
            }
            sleep_until(end).await;
        }
        "completed"
    }
    async fn measure(
        &self,
        client: &reqwest::Client,
        request: reqwest::Request,
        user: &mut User,
        hook: Option<Box<crate::hooks::Run>>,
    ) -> Sample {
        let checks = &self.steps[user.index].assert;
        let limit = self.profile.config.timeout_ms;
        let start = Instant::now();
        let mut status = 0;
        let mut body = Vec::new();
        let mut headers = Vec::new();
        let capture = hook.is_some()
            || checks.iter().any(|c| {
                c["target"]
                    .as_str()
                    .is_some_and(|t| t.starts_with(['$', '/']))
            });
        let has_hook = hook.is_some();
        let mut bytes = 0;
        let transfer = async {
            let mut response = client.execute(request).await.map_err(|_| "transport")?;
            status = response.status().as_u16();
            if let Some(jar) = &user.cookies {
                jar.receive(&response)
            }
            if has_hook
                || checks.iter().any(|v| {
                    v["target"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("header."))
                })
            {
                headers = response
                    .headers()
                    .iter()
                    .map(|(k, v)| {
                        (
                            k.to_string(),
                            String::from_utf8_lossy(v.as_bytes()).into_owned(),
                        )
                    })
                    .collect();
            }
            while let Some(chunk) = response.chunk().await.map_err(|_| "transport")? {
                bytes += chunk.len();
                if bytes > wingapi_http::client::LIMIT {
                    return Err("tooLarge");
                }
                if capture {
                    body.extend_from_slice(&chunk)
                }
            }
            Ok(())
        };
        let result = timeout(Duration::from_millis(limit), transfer).await;
        let micros = start.elapsed().as_micros() as u64;
        let error = match result {
            Err(_) => Some("timeout"),
            Ok(Err(reason)) => Some(reason),
            Ok(Ok(())) => {
                let mut res = Response {
                    bytes: bytes as u64,
                    status,
                    headers,
                    elapsed_ms: micros / 1000,
                    body: String::from_utf8(body).unwrap_or_default(),
                    ..Default::default()
                };
                let parsed = if capture {
                    api::body_json(&res.body)
                } else {
                    None
                };
                res.failures = api::check_values(&res, checks, parsed.as_ref());
                let mut expected = false;
                if let Some(hook) = hook {
                    let mut report = hook.after(&mut res, parsed.as_ref());
                    expected = report.expected_status;
                    if report
                        .commit(
                            &mut user.ctx.as_mut().unwrap().local,
                            &self.dynamic.as_ref().unwrap().0,
                        )
                        .is_err()
                    {
                        res.failures.push("变量冲突".into())
                    }
                }
                if !res.failures.is_empty() {
                    Some("assertion")
                } else if !expected
                    && !(200..300).contains(&status)
                    && !checks
                        .iter()
                        .any(|c| c["target"] == "status" && c["equals"] == status)
                {
                    Some("http")
                } else {
                    None
                }
            }
        };
        Sample {
            status,
            micros,
            error,
        }
    }
}
