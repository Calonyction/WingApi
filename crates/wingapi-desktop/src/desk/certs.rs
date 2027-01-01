//! 按项目和环境加载本机证书。私钥由钥匙串保存，规则文件只含公开证书和引用。
use super::*;
use certificates::{Bindings, Files, Rules, Secret};
use forms::input;
use preferences::{group, row};
use ring::digest::{SHA256, digest};
use std::collections::BTreeMap;
use std::sync::Arc;

mod ssl_curl;
pub(super) use ssl_curl::SslCurl;

#[cfg(all(target_os = "macos", not(test)))]
mod keys {
    use super::*;
    use security_framework::passwords::*;
    const SERVICE: &str = "WingApi · TLS Client Keys";

    pub fn load(id: &str) -> Result<Secret> {
        get_generic_password(SERVICE, id)
            .map(Secret::new)
            .map_err(|_| "未能读取客户端私钥，请解锁钥匙串或重新导入".into())
    }
    pub fn save(id: &str, secret: &[u8]) -> Result<()> {
        set_generic_password(SERVICE, id, secret).map_err(|_| "私钥未能保存到钥匙串".into())
    }
    pub fn remove(id: &str) -> Result<()> {
        match delete_generic_password(SERVICE, id) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == -25300 => Ok(()), // 钥匙串条目已不存在。
            Err(_) => Err("请在钥匙串中手动清理旧私钥".into()),
        }
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
mod keys {
    use super::*;
    const ERROR: &str = "客户端私钥需要 macOS 钥匙串";
    pub fn load(_: &str) -> Result<Secret> {
        Err(ERROR.into())
    }
    pub fn save(_: &str, _: &[u8]) -> Result<()> {
        Err(ERROR.into())
    }
    pub fn remove(_: &str) -> Result<()> {
        Err(ERROR.into())
    }
}

#[cfg(test)]
mod keys {
    use super::*;
    static VAULT: std::sync::Mutex<BTreeMap<String, Secret>> =
        std::sync::Mutex::new(BTreeMap::new());
    pub fn load(id: &str) -> Result<Secret> {
        VAULT
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .ok_or("测试私钥缺失".into())
    }
    pub fn save(id: &str, secret: &[u8]) -> Result<()> {
        VAULT
            .lock()
            .unwrap()
            .insert(id.into(), Secret::new(secret.to_vec()));
        Ok(())
    }
    pub fn remove(id: &str) -> Result<()> {
        VAULT.lock().unwrap().remove(id);
        Ok(())
    }
}

fn path(dir: &Path, project: &str, env: &str) -> PathBuf {
    let hash = digest(&SHA256, format!("{project}\0{env}").as_bytes());
    let name: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    dir.join("certificates").join(format!("{name}.json"))
}

fn read(path: &Path) -> Result<Rules> {
    if !path.try_exists().map_err(|_| "无法访问本机证书配置")? {
        return Ok(Rules::new());
    }
    serde_json::from_str(&read_text(path)?).map_err(|_| "本机证书配置损坏，请检查配置文件".into())
}

enum Change {
    Import(Files),
    Toggle,
    Remove,
}

fn update(
    path: &Path,
    mut rules: Arc<Rules>,
    host: String,
    change: Change,
) -> Result<(Arc<Rules>, String)> {
    let entries = Arc::make_mut(&mut rules);
    let mut inserted = None;
    let old = match change {
        Change::Import(files) => {
            let (mut profile, secret) = files.import()?;
            if entries.get(&host).is_some_and(|p| !p.enabled) {
                profile.set_enabled(false);
            }
            if let (Some(id), Some(key)) = (&profile.key_id, secret) {
                keys::save(id, &key)?;
                inserted = Some(id.clone());
            }
            entries.insert(host, profile)
        }
        Change::Toggle => {
            let p = entries.get_mut(&host).ok_or("未找到证书")?;
            p.set_enabled(!p.enabled);
            None
        }
        Change::Remove => entries.remove(&host),
    };
    let save = serde_json::to_string(entries)
        .map_err(|_| "证书配置编码失败".to_string())
        .and_then(|data| {
            if data.len() > 32 * 1024 * 1024 {
                return Err("本环境证书配置超过 32 MiB".into());
            }
            atomic(path, &data)
        });
    // 新配置落盘后再清理旧私钥，写入失败时原规则仍然可用。
    if let Err(err) = save {
        if let Some(id) = inserted {
            keys::remove(&id)?;
        }
        return Err(err);
    }
    let warning = old
        .and_then(|p| p.key_id)
        .and_then(|id| keys::remove(&id).err());
    Ok((rules, warning.unwrap_or_default()))
}

#[derive(Default)]
struct Form {
    editing: bool,
    importing: bool,
    host: String,
    files: Files,
    removing: Option<String>,
}

type Outcome = Result<(Arc<Rules>, String)>;
pub(super) struct Manager {
    pub env: String,
    path: PathBuf,
    rules: Result<Arc<Rules>>,
    job: Option<Receiver<Outcome>>,
    form: Form,
    sources: BTreeMap<String, ssl_curl::Paths>,
    message: String,
}

impl Desk {
    pub(in crate::desk) fn sync_certificates(&mut self, ui: &Ui<'_>) {
        if let Some(c) = &mut self.certs {
            c.poll();
            if c.job.is_some() {
                return;
            }
        }
        if !self.preferences.certificates {
            self.certs = None;
        } else if self
            .certs
            .as_ref()
            .is_none_or(|c| c.env != self.ctx.environment)
        {
            let env = self.ctx.environment.clone();
            let path = path(&self.dir, &self.ws.local_key(), &env);
            let mut manager = Manager {
                env,
                path,
                rules: Err("正在加载证书".into()),
                job: None,
                form: Form::default(),
                sources: BTreeMap::new(),
                message: String::new(),
            };
            // 没有证书的工作区无需创建后台任务。
            if matches!(manager.path.try_exists(), Ok(false)) {
                manager.rules = Ok(Arc::default());
            } else {
                manager.reload(ui.waker());
            }
            self.certs = Some(Box::new(manager));
        }
    }

    pub(super) fn cert_busy(&self) -> bool {
        self.certs.as_ref().is_some_and(|c| c.job.is_some())
    }
    pub(super) fn certificate_settings(&mut self, ui: &mut Ui<'_>) {
        group(ui, "", |ui| {
            row(
                ui,
                "使用自定义证书",
                tr("在所有项目中使用已启用的 CA 和客户端证书"),
                |ui| {
                    ui.switch(&mut self.preferences.certificates, "")
                        .aria_label(tr("使用自定义证书"))
                        .disabled(self.certs.as_ref().is_some_and(|c| c.job.is_some()));
                },
            );
        });
        if !self.preferences.certificates {
            return;
        }
        if let Some(c) = self
            .certs
            .as_mut()
            .filter(|c| c.env == self.ctx.environment)
        {
            let env = if c.env.is_empty() {
                tr("无环境")
            } else {
                &c.env
            };
            let project = if self.ws.manifest.name == "本地工作区" {
                tr("本地工作区")
            } else {
                &self.ws.manifest.name
            };
            let scope = format!("{project}  /  {env}");
            group(ui, "证书规则", |ui| c.render(ui, &scope));
        }
    }
    pub(super) fn clear_cert_form(&mut self) {
        if let Some(c) = &mut self.certs {
            c.form = Form::default();
        }
    }
}

impl Manager {
    #[cfg(test)]
    pub fn active(&self, env: &str) -> bool {
        self.env == env
            && self
                .rules
                .as_ref()
                .is_ok_and(|r| r.values().any(|p| p.enabled))
    }
    pub fn attach(&self, env: &str, plan: &mut Plan) -> Result<()> {
        if let Some(bindings) = self.bindings(env)? {
            plan.certificates(bindings);
        }
        Ok(())
    }
    pub fn bindings(&self, env: &str) -> Result<Option<Bindings>> {
        if self.env != env {
            return Err("正在切换证书环境，请稍后重试".into());
        }
        if self.job.is_some() {
            return Err(tr("请等待证书读写完成").into());
        }
        let rules = self.rules.as_ref().map_err(Clone::clone)?;
        Ok((!rules.is_empty()).then(|| Bindings {
            rules: rules.clone(),
            load_key: keys::load,
        }))
    }
    fn start(&mut self, wake: Waker, work: impl FnOnce(PathBuf) -> Outcome + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let path = self.path.clone();
        self.job = Some(rx);
        self.message.clear();
        std::thread::spawn(move || {
            let _ = tx.send(work(path));
            wake.wake();
        });
    }
    fn reload(&mut self, wake: Waker) {
        self.start(wake, |path| Ok((Arc::new(read(&path)?), String::new())));
    }
    fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        let result = match rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("证书读写中断".into()),
        };
        self.job = None;
        match result {
            Ok((rules, message)) => {
                self.sources.retain(|host, _| rules.contains_key(host));
                if self.form.importing && let Ok(host) = certificates::target(&self.form.host) {
                    self.sources.insert(host, ssl_curl::Paths::from(&self.form.files));
                }
                self.rules = Ok(rules);
                self.message = message;
                self.form = Form::default();
            }
            Err(err) if self.rules.is_err() => self.rules = Err(err),
            Err(err) => self.message = err,
        }
    }
}

pub(super) fn file(ui: &mut Ui<'_>, id: &'static str, label: &str, value: &mut Option<PathBuf>, hint: &str) {
    if let Some([path]) = ui.file_dialog_result(id) {
        *value = Some(path.clone());
    }
    ui.row()
        .w_fill()
        .h(34)
        .gap(10)
        .items_center()
        .children(|ui| {
            ui.text(label).w(118).text_sm().muted();
            if ui
                .button(tr("选择文件…"))
                .small()
                .aria_label(translated!("选择{label}", "Select {label}"))
                .clicked()
            {
                ui.show_file_dialog(id, FileDialog::open_file());
            }
            if let Some(path) = value {
                ui.text(path.file_name().unwrap_or_default().to_string_lossy())
                    .w_fill()
                    .truncate()
                    .tooltip(path.display().to_string());
                if ui
                    .button(translated!("移除", "Remove"))
                    .small()
                    .ghost()
                    .clicked()
                {
                    *value = None;
                }
            } else {
                ui.text(hint).text_sm().muted().w_fill().truncate();
            }
        });
}

impl Form {
    fn editor(
        &mut self,
        ui: &mut Ui<'_>,
        rules: &Rules,
        message: &mut String,
    ) -> Option<(String, Change)> {
        ui.text(translated!("仅当前项目和环境的 HTTPS 请求生效。私钥仅保存在本地，密码仅用于本次导入。",
            "Applies to HTTPS in this project and environment. Keys stay local. Passwords are used only for import."))
            .w_fill().text_sm().muted();
        input(
            ui,
            tr("证书主机"),
            &mut self.host,
            "api.example.com:443 / *.example.com",
            false,
        );
        let f = &mut self.files;
        file(ui, "tls-ca", tr("CA 证书"), &mut f.ca, "PEM / CRT / DER");
        file(
            ui,
            "tls-cert",
            tr("客户端证书"),
            &mut f.cert,
            "PEM / CRT / DER / P12 / PFX",
        );
        file(
            ui,
            "tls-key",
            tr("客户端私钥"),
            &mut f.key,
            &translated!("PEM · 证书已含私钥时留空", "PEM · Skip for bundled keys"),
        );
        input(
            ui,
            tr("证书密码"),
            &mut f.password,
            &translated!(
                "可选，用于加密私钥或 P12 / PFX",
                "Optional, for encrypted keys or P12 / PFX"
            ),
            true,
        );
        let target = certificates::target(&self.host);
        let replacing = target.as_ref().is_ok_and(|host| rules.contains_key(host));
        let mut change = None;
        let mut cancel = false;
        ui.row().w_fill().items_center().gap(8).children(|ui| {
            let action = if replacing {
                tr("替换整条规则")
            } else {
                tr("导入证书")
            };
            if ui.button(action).primary().clicked() {
                match &target {
                    Ok(host) => {
                        // 导入失败时保留文件选择，只需重新填写密码。
                        let files = Files {
                            ca: f.ca.clone(),
                            cert: f.cert.clone(),
                            key: f.key.clone(),
                            password: std::mem::take(&mut f.password),
                        };
                        change = Some((host.clone(), Change::Import(files)));
                    }
                    Err(e) => *message = e.clone(),
                }
            }
            if ui.button(tr("取消")).ghost().clicked() {
                cancel = true;
            }
            if let Ok(host) = target {
                ui.text(translated!("适用主机  {host}", "Applies to  {host}"))
                    .w_fill()
                    .truncate();
            } else {
                ui.text(translated!(
                    "默认端口 443，精确主机优先于单级通配符",
                    "Port 443 by default. Exact hosts take precedence over single-level wildcards."
                ))
                .w_fill()
                .muted()
                .text_sm();
            }
        });
        if cancel {
            *self = Self::default();
            message.clear();
        }
        change
    }

    fn render(
        &mut self,
        ui: &mut Ui<'_>,
        scope: &str,
        rules: &Rules,
        message: &mut String,
    ) -> Option<(String, Change)> {
        let danger = ui.theme().danger;
        let mut change = None;
        row(ui, scope, "", |ui| {
            if !self.editing && ui.button(tr("添加证书…")).small().clicked() {
                self.editing = true;
                self.removing = None;
                message.clear();
            }
        });
        if self.editing {
            line(ui);
            ui.column().w_fill().gap(6).py(12).children(|ui| {
                change = self.editor(ui, rules, message);
            });
        }
        if !message.is_empty() {
            ui.text(&*message).w_fill().text_color(danger);
        }
        if rules.is_empty() && !self.editing {
            line(ui);
            ui.row().w_fill().h(48).items_center().children(|ui| {
                ui.text(tr("当前环境尚未配置证书")).text_sm().muted();
            });
        }
        for (host, profile) in rules {
            ui.key(host, |ui| {
                line(ui);
                ui.row()
                    .w_fill()
                    .h(42)
                    .items_center()
                    .gap(10)
                    .children(|ui| {
                        let mut on = profile.enabled;
                        if ui
                            .switch(&mut on, "")
                            .aria_label(translated!("启用证书 {host}", "Enable certificate {host}"))
                            .changed()
                        {
                            change = Some((host.clone(), Change::Toggle));
                        }
                        ui.text(host).w_fill().mono().truncate().tooltip(host);
                        let kind = match (profile.has_ca(), profile.key_id.is_some()) {
                            (true, true) => "CA + mTLS",
                            (true, false) => "CA",
                            _ => "mTLS",
                        };
                        ui.text(kind).text_sm().muted();
                        let date = profile.expires();
                        let warning = profile.check_time().err().or_else(|| {
                            profile
                                .expires_soon()
                                .then(|| translated!("即将到期", "Expires soon"))
                        });
                        if let Some(warning) = warning {
                            ui.text(format!("{warning}  {date}"))
                                .text_sm()
                                .text_color(danger);
                        } else {
                            ui.text(translated!("{date} 到期", "Expires {date}"))
                                .text_sm()
                                .muted();
                        }
                        if self.removing.as_ref() == Some(host) {
                            if ui.button(tr("确认删除")).small().danger().clicked() {
                                change = Some((host.clone(), Change::Remove));
                            }
                            if ui.button(tr("取消")).small().ghost().clicked() {
                                self.removing = None;
                            }
                        } else {
                            if ui.button(translated!("替换", "Replace")).small().clicked() {
                                self.editing = true;
                                self.host = host.clone();
                                self.files = Files::default();
                                message.clear();
                            }
                            if ui.button(tr("删除")).small().ghost().clicked() {
                                self.removing = Some(host.clone());
                            }
                        }
                    });
            });
        }
        change
    }
}

impl Manager {
    fn render(&mut self, ui: &mut Ui<'_>, scope: &str) {
        if self.job.is_some() {
            ui.text(tr("请等待证书读写完成")).muted();
            return;
        }
        let rules = match &self.rules {
            Ok(rules) => rules,
            Err(err) => {
                let danger = ui.theme().danger;
                ui.text(err).w_fill().text_color(danger);
                if ui.button(tr("重试")).clicked() {
                    self.reload(ui.waker());
                }
                return;
            }
        };
        let change = self.form.render(ui, scope, rules, &mut self.message);
        if let Some((host, change)) = change {
            self.form.importing = matches!(change, Change::Import(_));
            let rules = rules.clone();
            self.start(ui.waker(), move |path| update(&path, rules, host, change));
        }
    }
}

#[cfg(test)]
pub(in crate::desk) fn test_identity(dir: &Path) -> Files {
    let cert = dir.join("client.crt");
    let key = dir.join("client.key");
    let config = dir.join("test.cnf");
    std::fs::write(&config, "[req]\ndistinguished_name=dn\nx509_extensions=v3\n[dn]\n[v3]\nsubjectAltName=DNS:localhost,IP:127.0.0.1\nbasicConstraints=CA:FALSE\n").unwrap();
    let result = std::process::Command::new(if cfg!(windows) { "openssl.exe" } else { "/usr/bin/openssl" })
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "2",
            "-subj",
            "/CN=localhost",
            "-config",
        ])
        .arg(config)
        .arg("-out")
        .arg(&cert)
        .arg("-keyout")
        .arg(&key)
        .output()
        .unwrap();
    assert!(result.status.success());
    Files {
        cert: Some(cert),
        key: Some(key),
        ..Files::default()
    }
}

#[test]
fn certificate_replacement_and_key_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let location = path(dir.path(), "project", "test");
    assert_ne!(location, path(dir.path(), "project", "dev"));
    assert_ne!(location, path(dir.path(), "other", "test"));
    let mut files = test_identity(dir.path());
    let cert = files.cert.clone();
    files.password = "test-only-passphrase".to_string().into();
    let host = "localhost:443".to_string();
    let (rules, _) = update(
        &location,
        Arc::default(),
        host.clone(),
        Change::Import(files),
    )
    .unwrap();
    let data = read_text(&location).unwrap();
    for value in ["PRIVATE KEY", "client.key", "test-only-passphrase"] {
        assert!(!data.contains(value));
    }
    let id = rules[&host].key_id.clone().unwrap();
    assert!(keys::load(&id).is_ok());
    assert!(rules[&host].expires_soon());
    assert!(
        update(
            &location,
            rules.clone(),
            host.clone(),
            Change::Import(Files::default())
        )
        .is_err()
    );
    assert_eq!(read(&location).unwrap()[&host].key_id.as_ref(), Some(&id));
    assert!(keys::load(&id).is_ok());
    let (rules, _) = update(&location, rules, host.clone(), Change::Toggle).unwrap();
    assert!(!read(&location).unwrap()[&host].enabled);
    assert!(keys::load(&id).is_ok());
    let ca = Files {
        ca: cert,
        ..Default::default()
    };
    let (rules, _) = update(&location, rules, host.clone(), Change::Import(ca)).unwrap();
    assert!(rules[&host].has_ca());
    assert!(!rules[&host].enabled);
    assert!(keys::load(&id).is_err());
    update(&location, rules, host, Change::Remove).unwrap();
    assert!(read(&location).unwrap().is_empty());
}

#[test]
#[ignore = "需要 Python 3 和本机回环端口"]
fn certificate_mutual_tls_after_reload() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let dir = tempfile::tempdir().unwrap();
    let mut files = test_identity(dir.path());
    files.ca = files.cert.clone();
    // 只监听回环地址，服务端强制校验本次测试临时生成的证书。
    let mut server = Command::new("python3")
        .current_dir(dir.path())
        .args([
            "-c",
            r#"
import socket, ssl
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain('client.crt', 'client.key')
ctx.load_verify_locations('client.crt')
ctx.verify_mode = ssl.CERT_REQUIRED
with socket.create_server(('127.0.0.1', 0)) as s:
    s.settimeout(10)
    print(s.getsockname()[1], flush=True)
    conn, _ = s.accept()
    conn.settimeout(5)
    with ctx.wrap_socket(conn, server_side=True) as c:
        assert c.getpeercert()
        assert c.recv(4096).startswith(b'GET ')
        c.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok')
"#,
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut port = String::new();
    BufReader::new(server.stdout.take().unwrap())
        .read_line(&mut port)
        .unwrap();
    let port = port.trim().parse::<u16>().unwrap();
    let host = format!("127.0.0.1:{port}");
    let ws = Workspace::create(&dir.path().join("project"), "TLS").unwrap();
    let path = path(dir.path(), &ws.local_key(), "");
    update(&path, Arc::default(), host.clone(), Change::Import(files)).unwrap();
    let mut desk = Desk::load(ws, dir.path().into());
    desk.certs = Some(Box::new(Manager {
        env: String::new(),
        rules: Ok(Arc::new(read(&path).unwrap())),
        path,
        job: None,
        form: Form::default(),
        sources: BTreeMap::new(),
        message: String::new(),
    }));
    desk.page().item.request.path = format!("https://{host}/");
    let mut plan = desk.plan().unwrap();
    let curl = plan.curl(false).unwrap();
    desk.sessions
        .attach("", &mut plan, desk.certs.as_deref())
        .unwrap();
    assert_eq!(plan.curl(false).unwrap(), curl);
    let (_cancel, token) = wingapi_app::cancellation();
    let result = execute(plan, token, false, None, |_| {});
    assert!(server.wait().unwrap().success());
    assert_eq!(result.unwrap().body, "ok");
}

#[test]
fn certificate_password_protected_bundle() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let files = test_identity(dir.path());
    let bundle = dir.path().join("client.p12");
    let exported = Command::new(if cfg!(windows) { "openssl.exe" } else { "/usr/bin/openssl" })
        .args(["pkcs12", "-export", "-in"])
        .arg(files.cert.unwrap())
        .arg("-inkey")
        .arg(files.key.unwrap())
        .args(["-passout", "env:WINGAPI_TEST_PASS", "-out"])
        .arg(&bundle)
        .env("WINGAPI_TEST_PASS", "only-for-test")
        .output()
        .unwrap();
    assert!(exported.status.success());
    let mut source = Files {
        cert: Some(bundle),
        ..Default::default()
    };
    assert!(source.import().is_err());
    source.password = "only-for-test".to_string().into();
    let (profile, secret) = source.import().unwrap();
    assert!(secret.is_some());
    assert!(profile.key_id.is_some());
}
