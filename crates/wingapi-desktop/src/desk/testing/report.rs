//! 统计只读取已发布的快照，不重复执行请求。
use super::*;

pub(super) fn report_view(ui: &mut Ui<'_>, r: &Value) {
    let muted = ui.theme().muted;
    let rate = r["successPercent"]
        .as_f64()
        .map_or_else(|| "—".to_owned(), |v| format!("{v:.2}%"));
    ui.row().w_fill().gap(8).children(|ui| {
        for (name, value) in [
            ("RPS", r["rps"].to_string()),
            (tr("成功率"), rate),
            (tr("已完成"), r["finished"].to_string()),
            (tr("失败"), r["failed"].to_string()),
        ] {
            ui.column()
                .w_fill()
                .p(12)
                .bg(muted)
                .rounded(8)
                .gap(6)
                .children(|ui| {
                    ui.text(name).text_sm().muted();
                    ui.heading(value);
                });
        }
    });
    ui.text(translated!(
        "在途 {} · 未发出 {} · 中止 {} · 预热 {}（失败 {}）",
        "Active {} · Dropped {} · Aborted {} · Warmup {} ({} failed)",
        r["active"],
        r["dropped"],
        r["aborted"],
        r["warmupSent"],
        r["warmupFailed"]
    ))
    .w_fill()
    .muted();
    if let Some(series) = r["intervals"].as_array() {
        ui.row().w_fill().gap(14).children(|ui| {
            for latency in [false, true] {
                ui.column().w_fill().gap(6).children(|ui| {
                    ui.text(if latency { "P95 · ms" } else { "RPS" })
                        .font_medium();
                    let points = series
                        .iter()
                        .map(|w| {
                            if latency {
                                &w["latencyMs"]["p95"]
                            } else {
                                &w["rps"]
                            }
                        })
                        .map(|v| v.as_f64().unwrap_or_default() as f32)
                        .collect::<Vec<_>>();
                    graph(ui, &points, latency);
                });
            }
        });
    }
    if let Some(stages) = r["stages"].as_array() {
        ui.text(tr("阶段统计")).font_medium();
        for g in stages {
            ui.text(format!(
                "{}–{} s     {} RPS   →   {} RPS      P95  {} ms     {} {}     {} {}",
                g["startSec"],
                g["endSec"],
                g["targetRps"],
                g["rps"],
                g["latencyMs"]
                    .get("p95")
                    .map_or("—".into(), Value::to_string),
                tr("已完成"),
                g["finished"],
                tr("失败"),
                g["failed"]
            ))
            .text_sm()
            .w_fill();
        }
    }
    if let Some(flows) = r["flows"].as_object() {
        ui.text(translated!(
            "流程 {} · 失败 {} · 未完成 {} · {} TPS",
            "Flows {} · Failed {} · Incomplete {} · {} TPS",
            flows["finished"],
            flows["failed"],
            flows["incomplete"],
            flows["tps"]
        ));
    }
    if let Some(checks) = r["thresholds"]["checks"].as_array() {
        for check in checks {
            let metric = check["metric"].as_str().unwrap_or("");
            let unit = if metric == "errorRate" { "%" } else { " ms" };
            let actual = check["actual"]
                .as_f64()
                .map_or("—".into(), |v| format!("{v:.2}{unit}"));
            ui.text(format!("{metric} < {}{unit}     {actual}", check["lt"]))
                .mono();
        }
    }
    if let Some(lat) = r.get("latencyMs") {
        line(ui);
        ui.text(translated!("响应耗时（毫秒）", "Response time (ms)"))
            .font_medium();
        ui.row().w_fill().gap(6).children(|ui| {
            for (key, label) in [
                ("avg", tr("平均")),
                ("p50", "P50"),
                ("p90", "P90"),
                ("p95", "P95"),
                ("p99", "P99"),
                ("max", "Max"),
            ] {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(label).muted().text_sm();
                    ui.text(format!("{:.2}", lat[key].as_f64().unwrap_or_default()))
                        .mono();
                });
            }
        });
    }
    for (key, label) in [("statusCodes", "HTTP"), ("errors", tr("错误"))] {
        if let Some(map) = r[key].as_object().filter(|m| !m.is_empty()) {
            let counts = map
                .iter()
                .map(|(k, v)| format!("{k} × {v}"))
                .collect::<Vec<_>>()
                .join("     ");
            ui.text(format!("{label}   {counts}")).mono().w_fill();
        }
    }
    if let Some(reason) = r["reason"].as_str() {
        let text = match reason {
            "rateLimited" => translated!("服务返回 429，已停止压测", "Stopped on HTTP 429"),
            "consecutiveFailures" => translated!(
                "连续 10 次失败，已停止压测",
                "Stopped after 10 consecutive failures"
            ),
            "thresholdFailed" => translated!("未达到通过条件", "Performance threshold missed"),
            "dropped" => translated!(
                "部分计划请求未发出",
                "Some scheduled requests were not sent"
            ),
            "noCompleteFlow" => translated!(
                "没有成功完成的流程，请核对步骤与发送总量",
                "No successful flow. Check the steps and request budget."
            ),
            "noSamples" => translated!("没有完成的请求", "No completed requests"),
            "requestFailed" => translated!("部分请求失败", "Requests failed"),
            _ => translated!(
                "压测任务异常结束 · {reason}",
                "Load test interrupted · {reason}"
            ),
        };
        ui.text(text).w_fill();
    }
}
