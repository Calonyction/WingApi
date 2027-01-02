//! 只读取正式版的公开校验清单，下载时固定版本，避免发布切换导致文件不匹配。
mod install;

use super::{App, Desktop, Ui, Waker, preferences, tr};
use ring::digest::{Context, SHA256};
use semver::Version;
use std::io::Write;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

const RELEASES: &str = "https://github.com/Calonyction/WingApi/releases";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Release {
    version: Version,
    file: String,
    hash: String,
}

fn release(manifest: &str, suffix: &str) -> Result<Release> {
    for line in manifest.lines() {
        let Some((hash, file)) = line.split_once("  ") else {
            continue;
        };
        let Some(number) = file
            .strip_prefix(if suffix == "_amd64.deb" {
                "wingapi_"
            } else {
                "WingApi-"
            })
            .and_then(|s| s.strip_suffix(suffix))
        else {
            continue;
        };
        if let Ok(version) = Version::parse(number)
            && version.pre.is_empty()
            && version.build.is_empty()
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Ok(Release {
                version,
                file: file.into(),
                hash: hash.to_ascii_lowercase(),
            });
        }
    }
    Err("找不到匹配的正式版安装包".into())
}

async fn fetch(url: String, out: &mut impl Write, limit: usize, seconds: u64) -> Result<String> {
    let mut response = reqwest::Client::builder()
        .https_only(true)
        .user_agent(concat!("WingApi/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(seconds))
        .build()?
        .get(url)
        .send()
        .await
        .map_err(|e| e.without_url())?
        .error_for_status()
        .map_err(|e| e.without_url())?;
    let mut digest = Context::new(&SHA256);
    let mut remaining = limit;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.without_url())? {
        remaining = remaining.checked_sub(chunk.len()).ok_or("安装包校验失败")?;
        digest.update(&chunk);
        out.write_all(&chunk)?;
    }
    Ok(digest
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

async fn check() -> Result<Release> {
    let mut sums = Vec::new();
    fetch(
        format!("{RELEASES}/latest/download/SHA256SUMS"),
        &mut sums,
        65536,
        20,
    )
    .await?;
    release(std::str::from_utf8(&sums)?, install::suffix()?)
}

async fn download(release: Release) -> Result<install::Package> {
    let dir = tempfile::Builder::new()
        .prefix(".wingapi-update-")
        .tempdir()?;
    let path = download_to(release, dir.path()).await?;
    install::prepare(dir, &path)
}

async fn download_to(release: Release, dir: &std::path::Path) -> Result<std::path::PathBuf> {
    let path = dir.join(&release.file);
    let url = format!("{RELEASES}/download/v{}/{}", release.version, release.file);
    let mut file = std::fs::File::create(&path)?;
    let hash = fetch(url, &mut file, 256 * 1024 * 1024, 600).await?;
    file.sync_all()?;
    drop(file);
    if hash != release.hash {
        return Err("安装包校验失败".into());
    }
    Ok(path)
}

#[derive(Default)]
enum Status {
    #[default]
    Idle,
    Downloading,
    Current,
    Available(Release),
    Ready(install::Package),
    Error(String),
}

#[derive(Default)]
pub(super) struct Updates {
    started: bool,
    status: Status,
    task: Option<Receiver<Result<Status>>>,
    prompt: bool,
}

impl Updates {
    fn start(&mut self, wake: Waker, automatic: bool) {
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        self.started = true;
        self.prompt = automatic;
        let status = std::mem::take(&mut self.status);
        if matches!(status, Status::Available(_)) {
            self.status = Status::Downloading;
        }
        std::thread::spawn(move || {
            let result = (|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                if let Status::Available(release) = status {
                    return runtime.block_on(download(release)).map(Status::Ready);
                }
                let latest = runtime.block_on(check())?;
                Ok(
                    if latest.version > Version::parse(env!("CARGO_PKG_VERSION"))? {
                        Status::Available(latest)
                    } else {
                        Status::Current
                    },
                )
            })();
            let _ = tx.send(result);
            wake.wake();
        });
    }

    pub(super) fn settings(&mut self, ui: &mut Ui<'_>) {
        let detail = match &self.status {
            Status::Idle if self.task.is_some() => tr("正在检查更新…").to_owned(),
            Status::Idle => "GitHub Releases".into(),
            Status::Downloading => tr("正在下载并校验更新…").into(),
            Status::Current => tr("已是最新版本").into(),
            Status::Available(r) => format!("WingApi v{}", r.version),
            Status::Ready(_) => tr("更新已就绪").into(),
            Status::Error(e) => tr(e).to_owned(),
        };
        preferences::row(ui, "WingApi", &detail, |ui| {
            let action = match self.status {
                Status::Available(_) | Status::Downloading => "下载更新",
                Status::Ready(_) => "安装并重启",
                _ => "检查更新",
            };
            if ui
                .button(tr(action))
                .small()
                .disabled(self.task.is_some())
                .clicked()
            {
                if matches!(self.status, Status::Ready(_)) {
                    self.prompt = true;
                } else {
                    self.start(ui.waker(), false);
                }
            }
        });
    }

    pub(super) fn poll(&mut self, ui: &mut Ui<'_>, automatic: bool) -> bool {
        if !std::mem::replace(&mut self.started, true) && automatic && !cfg!(test) {
            self.start(ui.waker(), true);
        }
        if let Some(rx) = &self.task {
            let result = match rx.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(_) => Err("更新失败，请在应用设置的关于页面重试".into()),
                Ok(result) => result,
            };
            self.task = None;
            if matches!(result, Ok(Status::Ready(_))) {
                self.prompt = true;
            }
            self.status = result.unwrap_or_else(|e| {
                if !self.prompt {
                    ui.toast(tr("更新失败，请在应用设置的关于页面重试"))
                        .danger();
                }
                Status::Error(e.to_string())
            });
            ui.request_repaint();
        }
        let (title, action) = match &self.status {
            Status::Available(r) => (
                translated!(
                    "发现新版本 WingApi v{}",
                    "WingApi v{} is available",
                    r.version
                ),
                "下载更新",
            ),
            Status::Ready(_) => (tr("更新已就绪").to_owned(), "安装并重启"),
            _ => return false,
        };
        if std::mem::take(&mut self.prompt) {
            ui.open_dialog("update");
        }
        if ui
            .alert_dialog("update", title)
            .confirm(tr(action))
            .cancel(tr("稍后提醒"))
            .confirmed()
        {
            if matches!(self.status, Status::Ready(_)) {
                return true;
            }
            self.start(ui.waker(), false);
            ui.toast(tr("正在下载并校验更新…"));
        }
        false
    }
}

impl Desktop {
    pub(super) fn install_update(&mut self, ui: &mut Ui<'_>) {
        // 沿用退出前的保存和任务检查，不允许更新流程放弃未保存的修改。
        if !self.close_requested(ui.window()) {
            self.quit = false;
            ui.toast(tr("请先保存更改并结束运行中的任务，再到关于页面安装更新"))
                .danger();
            return;
        }
        if let Ok(d) = &mut self.desk
            && let Status::Ready(package) = std::mem::take(&mut d.updates.status)
        {
            match package.install() {
                Ok(()) => ui.quit(),
                Err(e) => {
                    d.updates.status = Status::Error(e.to_string());
                    ui.toast(tr("更新失败，请在应用设置的关于页面重试"))
                        .danger();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_the_matching_stable_asset() {
        let hash = "b7".repeat(32);
        let manifest = format!(
            "{hash}  WingApi-0.1.9-macOS-x86_64.dmg\n{hash}  WingApi-0.1.10-macOS-arm64.dmg\n{hash}  wingapi_0.1.10_amd64.deb\n"
        );
        let mac = release(&manifest, "-macOS-arm64.dmg").unwrap();
        assert!(mac.version > Version::new(0, 1, 9));
        assert_eq!(mac.file, "WingApi-0.1.10-macOS-arm64.dmg");
        assert_eq!(mac.hash, hash);
        assert_eq!(
            release(&manifest, "_amd64.deb").unwrap().version,
            mac.version
        );
        assert!(release(&manifest, "-Linux-x86_64.tar.gz").is_err());
    }

    #[test]
    fn rejects_invalid_or_unstable_assets() {
        let suffix = "-Windows-x86_64.zip";
        for version in ["0.2.0-rc.1", "0.2.0+dev", "../0.2.0", "v0.2.0", "0.2"] {
            let line = format!("{}  WingApi-{version}{suffix}", "a".repeat(64));
            assert!(release(&line, suffix).is_err());
        }
        for hash in ["f".repeat(63), "g".repeat(64)] {
            assert!(release(&format!("{hash}  WingApi-0.2.0{suffix}"), suffix).is_err());
        }
    }
}
