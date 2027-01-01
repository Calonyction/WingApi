use super::*;

// 只在当前证书管理器中记住源文件路径，不持久化，也不读取钥匙串。
#[derive(Clone, Default)]
pub(super) struct Paths {
    ca: Option<PathBuf>,
    cert: Option<PathBuf>,
    key: Option<PathBuf>,
}

impl From<&Files> for Paths {
    fn from(files: &Files) -> Self {
        Self {
            ca: files.ca.clone(),
            cert: files.cert.clone(),
            key: files.key.clone(),
        }
    }
}

impl Paths {
    fn append(&self, command: &str) -> Result<String> {
        let mut out = command.to_owned();
        let path = |p: &PathBuf| {
            p.to_str()
                .filter(|s| !s.contains(['\r', '\n']) && p.is_file())
                .map(str::to_owned)
                .ok_or_else(|| {
                    translated!(
                        "文件不可用，请重新选择",
                        "File unavailable. Select it again."
                    )
                })
        };
        let ext = |p: &Path| {
            p.extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase()
        };
        if self.cert.is_none() && self.key.is_some() {
            return Err(tr("请先选择客户端证书").into());
        }
        if self.cert.is_none() && self.ca.is_none() {
            return Err(tr("请至少选择 CA 或客户端证书").into());
        }
        if let Some(ca) = &self.ca {
            if ext(ca) == "der" {
                return Err(translated!(
                    "请选择 PEM 格式的 CA 证书",
                    "Choose a PEM CA certificate"
                ));
            }
            out.push_str(&format!(" \\\n  --cacert {}", curl::quote(&path(ca)?)));
        }
        if let Some(cert) = &self.cert {
            match ext(cert).as_str() {
                "p12" | "pfx" if self.key.is_some() => {
                    return Err(tr("PFX / P12 已包含私钥，请移除单独的私钥").into());
                }
                "p12" | "pfx" => out.push_str(" \\\n  --cert-type P12"),
                "der" => out.push_str(" \\\n  --cert-type DER"),
                _ => {}
            }
            // --cert 将未转义的冒号视为密码分隔符。
            let name = path(cert)?.replace('\\', "\\\\").replace(':', "\\:");
            out.push_str(&format!(" \\\n  --cert {}", curl::quote(&name)));
        }
        if let Some(key) = &self.key {
            out.push_str(&format!(" \\\n  --key {}", curl::quote(&path(key)?)));
        }
        Ok(out)
    }
}

pub(in crate::desk) struct SslCurl {
    host: String,
    command: String,
    paths: Paths,
    error: String,
}

impl Desk {
    pub(in crate::desk) fn open_ssl_curl(&mut self, ui: &mut Ui<'_>) -> Result<()> {
        let doc = self.current().edits()?;
        let (url, command) = export_https_curl(&self.ws.manifest, &doc, &self.ctx)?;
        let host = certificates::target(url.origin().ascii_serialization().as_str())?;
        let mut paths = Paths::default();
        if let Some(manager) = &self.certs
            && let Some(bindings) = manager.bindings(&self.ctx.environment)?
            && let Some((rule, profile)) = certificates::lookup(&bindings.rules, &url)
            && profile.enabled
            && let Some(source) = manager.sources.get(rule)
        {
            paths = source.clone();
        }
        self.ssl_curl = Some(Box::new(SslCurl {
            host,
            command,
            paths,
            error: String::new(),
        }));
        ui.open_dialog("ssl-curl");
        Ok(())
    }

    pub(in crate::desk) fn ssl_curl_dialog(&mut self, ui: &mut Ui<'_>) {
        let Some(mut prompt) = self.ssl_curl.take() else {
            return;
        };
        if !ui.is_dialog_open("ssl-curl") || ui.dialog_dismissed("ssl-curl") {
            return;
        }
        let mut cancel = false;
        let mut copy = false;
        let f = &mut prompt.paths;
        ui.dialog("ssl-curl").title(tr("复制带 SSL 证书的完整 cURL")).children(|ui| {
            ui.text(&prompt.host).font_medium().w_fill().truncate();
            ui.text(translated!(
                "命令包含请求凭据和本机文件路径，不含私钥内容或证书密码。不会自动跟随重定向。",
                "Includes request credentials and local paths. No private key contents or certificate passwords. Redirects are disabled."
            )).text_sm().muted().w_fill();
            file(ui, "curl-ca", tr("CA 证书"), &mut f.ca, "PEM");
            file(ui, "curl-cert", tr("客户端证书"), &mut f.cert, "PEM / CRT / DER / P12 / PFX");
            file(ui, "curl-key", tr("客户端私钥"), &mut f.key, &translated!("证书已含私钥时留空", "Skip for bundled keys"));
            if !prompt.error.is_empty() {
                let danger = ui.theme().danger;
                ui.text(&prompt.error).text_color(danger).w_fill();
            }
            ui.row().items_center().w_fill().gap(8).children(|ui| {
                ui.spacer();
                cancel = ui.button(tr("取消")).ghost().clicked();
                copy = ui.button(tr("复制 cURL")).primary().disabled(f.ca.is_none() && f.cert.is_none()).clicked();
            });
        });
        if cancel {
            ui.close_dialog("ssl-curl");
            return;
        }
        if copy {
            match prompt.paths.append(&prompt.command) {
                Ok(text) => {
                    ui.close_dialog("ssl-curl");
                    self.finish_copy(ui, Ok(text), false);
                    return;
                }
                Err(e) => prompt.error = e,
            }
        }
        self.ssl_curl = Some(prompt);
    }
}

#[test]
fn ssl_curl_quotes_bundle_paths_and_rejects_missing_files() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("client's test.PFX");
    std::fs::write(&bundle, "sample-only").unwrap();
    let mut paths = Paths {
        cert: Some(bundle.clone()),
        ..Paths::default()
    };
    let text = paths.append("curl https://localhost").unwrap();
    assert!(text.contains("--cert-type P12") && text.contains(r"client'\''s test.PFX"));
    assert!(!text.contains("sample-only") && !text.contains("--key"));
    paths.key = Some(bundle);
    assert!(paths.append("curl https://localhost").is_err());
    paths.key = None;
    paths.cert = Some(dir.path().join("missing.pem"));
    assert!(paths.append("curl https://localhost").is_err());
}
