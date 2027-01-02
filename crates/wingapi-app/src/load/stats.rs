//! 样本按发出时刻归属阶段和窗口。每轮最多 6000 个正式样本，按需计算精确分位数。
use super::*;

#[derive(Clone, Default)]
struct Group {
    times: Vec<u64>,
    failed: u64,
}
impl Group {
    fn add(&mut self, s: &Sample) {
        self.times.push(s.micros);
        self.failed += u64::from(s.error.is_some());
    }
    fn summary(&mut self, secs: f64) -> Value {
        let n = self.times.len();
        let mut out = json!({"finished":n,"failed":self.failed,"rps":(n as f64*100./secs.max(1.)).round()/100.});
        if n > 0 {
            self.times.sort_unstable();
            let p = |pct: usize| self.times[(n * pct).div_ceil(100) - 1] as f64 / 1000.;
            out["latencyMs"] = json!({"avg":self.times.iter().sum::<u64>() as f64/n as f64/1000.,"p50":p(50),"p90":p(90),"p95":p(95),"p99":p(99),"max":p(100)});
            out["successPercent"] =
                json!(((n as u64 - self.failed) as f64 * 10000. / n as f64).round() / 100.);
        } else {
            out["successPercent"] = Value::Null
        }
        out
    }
}
#[derive(Clone, Default)]
pub(super) struct Stats {
    pub state: &'static str,
    pub start: Option<Instant>,
    end: Option<Instant>,
    pub active: usize,
    pub warmup_sent: u64,
    pub warmup_failed: u64,
    pub sent: Vec<u64>,
    pub dropped: Vec<u64>,
    pub iterations: u64,
    pub failed_iterations: u64,
    pub incomplete: usize,
    codes: BTreeMap<u16, u64>,
    errors: BTreeMap<&'static str, u64>,
    total: Group,
    phases: Vec<Group>,
    windows: Vec<Group>,
    steps: Vec<Group>,
    interval: u64,
}
impl Stats {
    pub fn record(&mut self, s: &Sample, phase: usize, second: u64, index: usize) {
        self.total.add(s);
        if s.status != 0 {
            *self.codes.entry(s.status).or_default() += 1
        }
        if let Some(error) = s.error {
            *self.errors.entry(error).or_default() += 1
        }
        if !self.phases.is_empty() {
            self.phases[phase].add(s)
        }
        if let Some(window) = second.checked_div(self.interval) {
            self.windows[window as usize].add(s)
        }
        if !self.steps.is_empty() {
            self.steps[index].add(s)
        }
    }
}
pub struct Run {
    stats: Arc<Mutex<Stats>>,
    task: tokio::task::JoinHandle<()>,
    cancel: Option<crate::Cancel>,
    profile: Profile,
    ids: Vec<String>,
    id: String,
}
impl Run {
    pub(super) fn start(plan: Plan) -> Result<Self> {
        let runtime = crate::http_runtime()?;
        let profile = plan.profile.clone();
        let len = profile.stages.len().max(1);
        let ids: Vec<_> = plan.steps.iter().map(|i| i.id.clone()).collect();
        let interval = profile.interval.unwrap_or_default();
        let stats = Arc::new(Mutex::new(Stats {
            sent: vec![0; len],
            dropped: vec![0; len],
            phases: vec![Group::default(); profile.stages.len()],
            steps: if ids.len() > 1 {
                vec![Group::default(); ids.len()]
            } else {
                vec![]
            },
            windows: if interval > 0 {
                vec![Group::default(); profile.config.duration.div_ceil(interval) as usize]
            } else {
                vec![]
            },
            interval,
            ..Default::default()
        }));
        let shared = stats.clone();
        let (cancel, token) = crate::cancellation();
        let task = runtime.spawn(async move {
            let state = tokio::select! {biased; _=token.0=>"cancelled",s=plan.drive(&shared)=>s};
            let mut s = shared.lock().unwrap();
            s.end = Some(Instant::now());
            s.state = state;
        });
        Ok(Self {
            stats,
            task,
            cancel: Some(cancel),
            profile,
            ids,
            id: api::id("load"),
        })
    }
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
        let finished = self.finished();
        let mut s = self.stats.lock().unwrap().clone();
        let done = s.end.is_some();
        let elapsed = s.start.map_or(0., |t| {
            (s.end.unwrap_or_else(Instant::now) - t).as_secs_f64()
        });
        let duration = self.profile.config.duration;
        let seconds = if s.state == "warmup" {
            0.
        } else {
            elapsed.min(duration as f64)
        };
        let count = s.total.times.len() as u64;
        let mut out = s.total.summary(elapsed);
        let dropped = s.dropped.iter().sum::<u64>();
        let mut limits = Vec::new();
        let mut breach = false;
        let mut tolerance = false;
        for (name, limit) in &self.profile.thresholds {
            let actual = if name == "errorRate" {
                tolerance = true;
                (count != 0).then(|| s.total.failed as f64 * 100. / count as f64)
            } else {
                out["latencyMs"][name].as_f64()
            };
            let pass = actual.is_some_and(|n| n < *limit);
            breach |= !pass;
            limits.push(json!({"metric":name,"lt":limit,"actual":actual,"passed":pass}));
        }
        let reason = match s.state {
            "completed" if count == 0 => "noSamples",
            "completed" if dropped != 0 => "dropped",
            "completed" if breach => "thresholdFailed",
            "completed" if s.total.failed > 0 && !tolerance => "requestFailed",
            "completed" if self.ids.len() > 1 && s.iterations == s.failed_iterations => {
                "noCompleteFlow"
            }
            "completed" | "running" | "warmup" | "cancelled" | "" => "",
            other => other,
        };
        let state = match s.state {
            _ if !done && finished => "failed",
            _ if !done && self.cancel.is_none() => "stopping",
            "" => "starting",
            _ if !reason.is_empty() => "failed",
            state => state,
        };
        let extra = json!({"runId":self.id,"state":state,"config":self.profile.config,"elapsedMs":(elapsed*1000.) as u64,
            "reason":(!reason.is_empty()).then_some(reason),"redacted":true,
            "warmupSent":s.warmup_sent,"warmupFailed":s.warmup_failed,"sent":s.sent.iter().sum::<u64>(),
            "active":if done{0}else{s.active},"aborted":if done{s.active}else{0},
            "passed":count-s.total.failed,"dropped":dropped,"statusCodes":s.codes,"errors":s.errors});
        out.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        if !limits.is_empty() {
            out["thresholds"] = json!({"passed":if done && s.state=="completed"{Some(!breach)}else{None},"checks":limits});
        }
        if !s.phases.is_empty() {
            let mut from = 0;
            out["stages"] = Value::Array(
                s.phases
                    .iter_mut()
                    .enumerate()
                    .map(|(i, g)| {
                        let stage = self.profile.stages[i];
                        let mut v =
                            g.summary((seconds - from as f64).clamp(0., stage.duration as f64));
                        v["startSec"] = json!(from);
                        from += stage.duration;
                        v["endSec"] = json!(from);
                        v["targetRps"] = json!(stage.rps);
                        v["sent"] = json!(s.sent[i]);
                        v["dropped"] = json!(s.dropped[i]);
                        v
                    })
                    .collect(),
            )
        }
        if s.interval != 0 {
            out["intervals"] = Value::Array(
                s.windows
                    .iter_mut()
                    .enumerate()
                    .take_while(|(i, _)| ((*i as u64 * s.interval) as f64) < seconds)
                    .map(|(i, g)| {
                        let from = i as u64 * s.interval;
                        let to = (from + s.interval).min(duration);
                        let mut v = g.summary((to as f64).min(seconds) - from as f64);
                        v["startSec"] = json!(from);
                        v["endSec"] = json!(to);
                        v
                    })
                    .collect(),
            )
        }
        if !s.steps.is_empty() {
            out["steps"] = Value::Array(
                s.steps
                    .iter_mut()
                    .enumerate()
                    .map(|(i, g)| {
                        let mut v = g.summary(elapsed);
                        v["id"] = json!(self.ids[i]);
                        v["index"] = json!(i);
                        v
                    })
                    .collect(),
            );
            out["flows"] = json!({"finished":s.iterations,"failed":s.failed_iterations,"incomplete":s.incomplete,
                "tps":((s.iterations-s.failed_iterations) as f64*100./elapsed.max(1.)).round()/100.});
        }
        out
    }
}
