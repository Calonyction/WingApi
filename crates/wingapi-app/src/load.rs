//! 单接口压测。预览只解析静态请求，启动后使用独立连接池，统计中不保留请求和响应内容。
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

pub struct Plan {
    http: Http,
    origin: String,
    config: Config,
    checks: Vec<Value>,
}

impl Plan {
    pub fn new(m: &Manifest, item: &Item, ctx: &Context, config: Config) -> Result<Self> {
        config.validate()?;
        let production = |name: &str| {
            name.to_lowercase().split(['-', '_', ' ', '.']).any(|part| {
                matches!(part, "prod" | "production" | "live")
                    || part.contains("生产")
                    || part.contains("线上")
            })
        };
        if item.deleted || production(&ctx.environment) {
            return Err("请选择已授权的非生产测试环境".into());
        }
        let plan = api::prepare(m, item, ctx)?;
        let h = plan.http;
        if !matches!(h.method.as_str(), "GET" | "HEAD" | "POST")
            || h.has_files()
            || h.mode == "multipart"
            || h.body.len() > wingapi_http::client::LIMIT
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
        let url = url::Url::parse(&h.path).map_err(|_| "压测地址无效")?;
        if production(url.host_str().unwrap_or_default()) {
            return Err("不允许对生产地址进行压测".into());
        }
        let origin = url.origin().ascii_serialization();
        Ok(Self {
            http: h,
            origin,
            config,
            checks: plan.checks,
        })
    }
    pub fn authorize(&self, origin: &str, post: bool) -> Result<()> {
        if crate::scripts::origin(origin, true)? != self.origin
            || (self.http.method == "POST" && !post)
        {
            return Err("请核对压测目标来源，POST 还需单独授权".into());
        }
        Ok(())
    }
    pub fn preview(&self) -> Value {
        json!({"method":self.http.method,"origin":self.origin,"config":self.config,
            "maxRequests":self.config.rate()*(self.config.duration+self.config.warmup),
            "assertions":self.checks.len(),"redirects":false,"redacted":true})
    }
    pub fn start(self, origin: &str, post: bool) -> Result<Run> {
        self.authorize(origin, post)?;
        let runtime = crate::http_runtime()?;
        let stats = Arc::new(Mutex::new(Stats::default()));
        let shared = stats.clone();
        let (cancel, token) = crate::cancellation();
        let config = self.config;
        let task = runtime.spawn(async move {
            let result = tokio::select! {
                biased;
                _ = token.0 => "cancelled",
                state = self.drive(&shared) => state,
            };
            let mut s = shared.lock().unwrap();
            s.end = Some(Instant::now());
            s.state = result;
        });
        Ok(Run {
            stats,
            task,
            cancel: Some(cancel),
            config,
        })
    }
    async fn drive(self, shared: &Mutex<Stats>) -> &'static str {
        let cfg = self.config;
        let Ok(template) = wingapi_http::client::load_template(self.http, cfg.concurrency) else {
            return "clientError";
        };
        let checks = Arc::new(self.checks);
        let mut recent = VecDeque::new();
        let mut consecutive = 0;
        for (warm, secs) in [(true, cfg.warmup), (false, cfg.duration)] {
            if secs == 0 {
                continue;
            }
            let start = Instant::now();
            let end = start + SECOND * secs as u32;
            {
                let mut s = shared.lock().unwrap();
                s.state = if warm { "warmup" } else { "running" };
                s.start = Some(start);
            }
            let mut active = JoinSet::<Sample>::new();
            let mut next = start;
            let mut slot = 0;
            while next < end || !active.is_empty() {
                let can_send = next < end && (cfg.rps != 0 || active.len() < cfg.concurrency);
                let result = tokio::select! {
                    biased;
                    sample = active.join_next(), if !active.is_empty() => sample,
                    _ = sleep_until(next), if can_send => None,
                };
                let mut s = shared.lock().unwrap();
                if let Some(done) = result {
                    let Ok(sample) = done else {
                        return "workerError";
                    };
                    s.active -= 1;
                    consecutive = if sample.error.is_some() {
                        consecutive + 1
                    } else {
                        0
                    };
                    if warm {
                        s.warmup_failed += u64::from(sample.error.is_some());
                    } else {
                        s.record(&sample);
                    }
                    if sample.status == 429 {
                        return "rateLimited";
                    }
                    if consecutive >= 10 {
                        return "consecutiveFailures";
                    }
                    continue;
                }

                let now = Instant::now();
                if cfg.rps > 0 {
                    // 使用起点计算绝对时刻，避免相对计时累积漂移。错过的时间槽不补发。
                    let current = ((now - start).as_nanos() as u64 * cfg.rps / 1_000_000_000)
                        .min(cfg.rps * secs);
                    if !warm {
                        s.dropped += current.saturating_sub(slot)
                    }
                    slot = current.max(slot) + 1;
                    next = start + Duration::from_nanos((slot * 1_000_000_000).div_ceil(cfg.rps));
                }
                if now >= end {
                    next = end;
                    continue;
                }
                if active.len() >= cfg.concurrency {
                    if !warm {
                        s.dropped += 1
                    }
                    continue;
                }
                // 固定并发按空位补发，保留最近一秒的发送记录以限制瞬时负载。
                if cfg.rps == 0 {
                    recent.push_back(now);
                    next = if recent.len() == MAX_RPS as usize {
                        recent.pop_front().unwrap() + SECOND
                    } else {
                        now
                    };
                }
                let Some(request) = template.try_clone() else {
                    return "clientError";
                };
                if warm {
                    s.warmup_sent += 1
                } else {
                    s.sent += 1
                }
                s.active += 1;
                active.spawn(measure(request, checks.clone(), cfg.timeout_ms));
            }
            sleep_until(end).await;
        }
        "completed"
    }
}

struct Sample {
    status: u16,
    micros: u64,
    error: Option<&'static str>,
}

async fn measure(request: reqwest::RequestBuilder, checks: Arc<Vec<Value>>, limit: u64) -> Sample {
    let start = Instant::now();
    let mut status = 0;
    let mut body = Vec::new();
    let mut headers = Vec::new();
    let capture = checks.iter().any(|c| {
        c["target"]
            .as_str()
            .is_some_and(|t| t.starts_with(['$', '/']))
    });
    let transfer = async {
        let mut response = request.send().await.map_err(|_| "transport")?;
        status = response.status().as_u16();
        if !checks.is_empty() {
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
        let mut bytes = 0;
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
            let res = Response {
                status,
                headers,
                elapsed_ms: micros / 1000,
                body: String::from_utf8(body).unwrap_or_default(),
                ..Default::default()
            };
            if !checks.is_empty() && !api::assertions(&res, &checks).is_empty() {
                Some("assertion")
            } else if !(200..300).contains(&status)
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

#[derive(Default)]
struct Stats {
    state: &'static str,
    start: Option<Instant>,
    end: Option<Instant>,
    active: usize,
    warmup_sent: u64,
    warmup_failed: u64,
    sent: u64,
    dropped: u64,
    failed: u64,
    codes: BTreeMap<u16, u64>,
    errors: BTreeMap<&'static str, u64>,
    times: Vec<u64>,
}
impl Stats {
    fn record(&mut self, sample: &Sample) {
        self.times.push(sample.micros);
        if sample.status != 0 {
            *self.codes.entry(sample.status).or_default() += 1
        }
        if let Some(error) = sample.error {
            self.failed += 1;
            *self.errors.entry(error).or_default() += 1;
        }
    }
}

pub struct Run {
    stats: Arc<Mutex<Stats>>,
    task: tokio::task::JoinHandle<()>,
    cancel: Option<crate::Cancel>,
    config: Config,
}
impl Run {
    pub fn stop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.stop()
        }
    }
    pub fn finished(&self) -> bool {
        self.task.is_finished()
    }
    pub fn wait(mut self) -> Result<Value> {
        crate::http_runtime()?
            .block_on(&mut self.task)
            .map_err(|_| "压测任务中断")?;
        Ok(self.snapshot())
    }
    pub fn snapshot(&self) -> Value {
        let s = self.stats.lock().unwrap();
        let elapsed = s.start.map_or(0., |t| {
            (s.end.unwrap_or_else(Instant::now) - t).as_secs_f64()
        });
        let mut times = s.times.clone();
        let count = times.len() as u64;
        let done = s.end.is_some();
        let state = match s.state {
            _ if !done && self.task.is_finished() => "failed",
            _ if !done && self.cancel.is_none() => "stopping",
            "" => "starting",
            "completed" if s.failed > 0 || count == 0 || s.dropped > 0 => "failed",
            "completed" | "running" | "warmup" | "cancelled" => s.state,
            _ => "failed",
        };
        let mut out = json!({"state":state,"config":self.config,"elapsedMs":(elapsed*1000.) as u64,
            "reason":if state=="failed" && s.state!="completed"{Some(s.state)}else{None},
            "warmupSent":s.warmup_sent,"warmupFailed":s.warmup_failed,"sent":s.sent,
            "active":if done{0}else{s.active},"aborted":if done{s.active}else{0},
            "finished":count,"failed":s.failed,"passed":count-s.failed,"dropped":s.dropped,
            "statusCodes":s.codes,"errors":s.errors,
            "successPercent":if count>0 {Some(((count-s.failed) as f64 * 10000. / count as f64).round()/100.)}else{None},
            "rps":if elapsed>0. {(count as f64/elapsed.max(1.)*100.).round()/100.} else{0.}});
        drop(s);
        // 采样数量受速率和时长上限约束，只在查看报告时计算精确分位数。
        if count != 0 {
            times.sort_unstable();
            let pct = |p: u64| times[((count * p).div_ceil(100) - 1) as usize] as f64 / 1000.;
            out["latencyMs"] = json!({"avg":times.iter().sum::<u64>() as f64/count as f64/1000.,
                "p50":pct(50),"p90":pct(90),"p95":pct(95),"p99":pct(99),"max":pct(100)});
        }
        out
    }
}
