//! CLI、桌面和 MCP 共享负载参数与预算计算。
use super::{Config, MAX_RPS};
use crate::api::{Result, Vars};
use serde::Serialize;
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy, Serialize)]
pub struct Stage {
    pub rps: u64,
    pub duration: u64,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub config: Config,
    pub stages: Vec<Stage>,
    pub interval: Option<u64>,
    pub cookies: bool,
    pub thresholds: Vec<(String, f64)>,
    #[serde(skip)]
    pub(crate) rows: Arc<Vec<Vars>>,
}
impl Profile {
    pub fn stages(&mut self, text: &str) -> Result<()> {
        let mut stages = vec![];
        let mut total = 0;
        for part in text.split(',') {
            let (r, s) = part
                .trim()
                .split_once(':')
                .ok_or("阶段格式 10:20s,30:20s")?;
            let rps = r.parse::<u64>().map_err(|_| "阶段 RPS 无效")?;
            let duration = s
                .strip_suffix('s')
                .unwrap_or(s)
                .parse::<u64>()
                .map_err(|_| "阶段时长无效")?;
            if !(1..=MAX_RPS).contains(&rps)
                || !(1..=60).contains(&duration)
                || total + duration > 60
            {
                return Err("阶段 RPS 1–100，总时长 1–60 秒".into());
            }
            total += duration;
            stages.push(Stage { rps, duration });
        }
        self.config.duration = total;
        self.config.rps = stages[0].rps;
        self.stages = stages;
        Ok(())
    }
    pub fn thresholds(&mut self, text: &str) -> Result<()> {
        let mut limits = vec![];
        for entry in text.split(',') {
            let (metric, limit) = entry
                .trim()
                .split_once('<')
                .ok_or("阈值格式 p95<500,errorRate<1%")?;
            let limit = match metric {
                "p50" | "p90" | "p95" | "p99" | "avg" | "max" => {
                    limit.strip_suffix("ms").unwrap_or(limit)
                }
                "errorRate" => limit.strip_suffix('%').ok_or("错误率需要百分号")?,
                _ => return Err("不支持的压测指标".into()),
            };
            let n = limit.parse::<f64>().map_err(|_| "阈值无效")?;
            if !n.is_finite()
                || n <= 0.
                || metric == "errorRate" && n > 100.
                || limits.iter().any(|(k, _): &(String, f64)| k == metric)
            {
                return Err("阈值无效或重复".into());
            }
            limits.push((metric.to_owned(), n));
        }
        self.thresholds = limits;
        Ok(())
    }
    pub fn data(&mut self, path: &Path) -> Result<()> {
        self.rows = Arc::new(crate::postman::read_rows(path, 7000)?);
        Ok(())
    }
    pub(crate) fn validate(&self) -> Result<()> {
        self.config.validate()?;
        if self.interval.is_some_and(|n| !(1..=60).contains(&n)) {
            return Err("统计间隔 1–60 秒".into());
        }
        if !self.stages.is_empty()
            && (self.stages.len() > 60
                || self
                    .stages
                    .iter()
                    .any(|s| !(1..=MAX_RPS).contains(&s.rps) || !(1..=60).contains(&s.duration))
                || self.stages.iter().map(|s| s.duration).sum::<u64>() != self.config.duration
                || self.stages[0].rps != self.config.rps)
        {
            return Err("负载阶段配置无效".into());
        }
        Ok(())
    }
    pub(crate) fn schedule(&self) -> Vec<Stage> {
        if self.stages.is_empty() {
            vec![Stage {
                duration: self.config.duration,
                rps: self.config.rps,
            }]
        } else {
            self.stages.clone()
        }
    }
}
