//! 证书按 HTTPS 主机、端口精确选取。每条配置持有独立连接池，替换后不复用旧身份。
use crate::{client, session::Session};
use base64::{Engine, engine::general_purpose::STANDARD};
use der::DateTime;
use reqwest::{Certificate, Client, Identity, Url};
use rustls_pki_types::{
    CertificateDer,
    pem::{self, PemObject, SectionKind},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::OnceCell;
use wingapi_domain::api::{Result, id};
use zeroize::Zeroizing;

pub type Rules = BTreeMap<String, Profile>;
pub type Secret = Zeroizing<Vec<u8>>;

#[derive(Clone)]
pub struct Bindings {
    pub rules: Arc<Rules>,
    pub load_key: fn(&str) -> Result<Secret>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub enabled: bool,
    pub key_id: Option<String>,
    ca: String,
    chain: String,
    start: u64,
    end: u64,
    #[serde(skip)]
    pool: Arc<OnceCell<Client>>,
}

#[derive(Default)]
pub struct Files {
    pub ca: Option<PathBuf>,
    pub cert: Option<PathBuf>,
    pub key: Option<PathBuf>,
    pub password: Zeroizing<String>,
}

pub fn target(input: &str) -> Result<String> {
    let input = input.trim();
    let raw = if input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&raw).map_err(|_| "请输入 HTTPS 地址或主机名")?;
    let host = url.host_str().ok_or("缺少证书主机")?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || input.contains(['\\', '{', '}'])
        || host.contains('*') && !host.starts_with("*.")
        || host.starts_with("*.")
            && (host[2..].contains('*')
                || !host[2..].contains('.')
                || host[2..].parse::<std::net::IpAddr>().is_ok())
        || host.split('.').any(str::is_empty)
    {
        return Err("仅支持 HTTPS 主机或 *.example.com，可指定端口".into());
    }
    Ok(format!("{host}:{}", url.port_or_known_default().unwrap()))
}

pub fn lookup<'a>(rules: &'a Rules, url: &Url) -> Option<(&'a String, &'a Profile)> {
    if url.scheme() != "https" {
        return None;
    }
    let host = url.host_str()?;
    let port = url.port_or_known_default()?;
    rules.get_key_value(&format!("{host}:{port}")).or_else(|| {
        let url::Host::Domain(domain) = url.host()? else {
            return None;
        };
        let (_, suffix) = domain.split_once('.')?;
        rules.get_key_value(&format!("*.{suffix}:{port}"))
    })
}

impl Session {
    pub(crate) async fn client(&self, url: &Url) -> Result<Client> {
        let via = if let Some(route) = &self.proxy {
            route.resolve(url)?.map(|(proxy, secure)| (route, proxy, secure))
        } else {
            None
        };
        if let Some(bindings) = &self.certificates
            && let Some((_, profile)) = lookup(&bindings.rules, url)
            && profile.enabled
        {
            profile.check_time()?;
            let (pool, proxy) = match via {
                // 不把目标服务的客户端证书或自定义信任根交给外层代理握手。
                Some((_, _, true)) => return Err("自定义证书请使用 HTTP 隧道代理或绕过代理".into()),
                Some((route, proxy, false)) => (route.cert_pool(&profile.pool), Some(proxy)),
                None => (profile.pool.clone(), None),
            };
            return pool
                .get_or_try_init(|| async {
                    let p = profile.clone();
                    let load = bindings.load_key;
                    tokio::task::spawn_blocking(move || {
                        let key = p.key_id.as_deref().map(load).transpose()?;
                        p.build(key.as_deref().map(Vec::as_slice), proxy)
                    })
                    .await
                    .map_err(|_| "证书加载中断")?
                })
                .await
                .cloned();
        }
        if let Some((route, proxy, secure)) = via {
            return route.client(url, proxy, secure);
        }
        client::client(url).cloned()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Profile {
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.pool = Arc::default();
        }
    }
    pub fn pem(&self) -> (&str, &str) {
        (&self.ca, &self.chain)
    }
    pub fn has_ca(&self) -> bool {
        !self.ca.is_empty()
    }
    pub fn expires(&self) -> String {
        DateTime::from_unix_duration(Duration::from_secs(self.end))
            .map(|d| format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day()))
            .unwrap_or_default()
    }
    pub fn expires_soon(&self) -> bool {
        self.end <= now() + 30 * 86400
    }
    pub fn check_time(&self) -> Result<()> {
        let time = now();
        if time < self.start {
            Err("证书尚未生效".into())
        } else if time >= self.end {
            Err("证书已过期，请替换证书".into())
        } else {
            Ok(())
        }
    }
    fn build(&self, key: Option<&[u8]>, proxy: Option<reqwest::Proxy>) -> Result<Client> {
        let mut builder = client::builder(true);
        if let Some(proxy) = proxy {
            builder = builder.proxy(proxy);
        }
        if self.has_ca() {
            let roots =
                Certificate::from_pem_bundle(self.ca.as_bytes()).map_err(|_| "CA 证书格式错误")?;
            if roots.is_empty() {
                return Err("未找到 CA 证书".into());
            }
            for root in roots {
                builder = builder.add_root_certificate(root)
            }
        }
        if !self.chain.is_empty() {
            let mut identity = Zeroizing::new(self.chain.as_bytes().to_vec());
            identity.extend_from_slice(key.ok_or("缺少客户端私钥")?);
            builder = builder
                .identity(Identity::from_pem(&identity).map_err(|_| "客户端证书或私钥格式错误")?);
        }
        builder
            .build()
            .map_err(|_| "请检查 X.509 v3 证书链、私钥格式及证书与私钥是否匹配".into())
    }
}

// 密码只经匿名管道传入。解析使用系统程序，不在磁盘生成解密文件。
fn openssl(args: &[&str], path: Option<&Path>, input: &[u8]) -> Result<Secret> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("openssl.exe");
        cmd.creation_flags(0x08000000);
        cmd
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new("/usr/bin/openssl");
    cmd.env_clear().env("LC_ALL", "C").args(args);
    if let Some(path) = path {
        cmd.arg("-in").arg(path);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "无法启动系统 OpenSSL")?;
    let write = child.stdin.take().unwrap().write_all(input);
    let output = child.wait_with_output().map_err(|_| "无法读取证书")?;
    let data = Zeroizing::new(output.stdout);
    if !output.status.success() || write.is_err() {
        return Err("证书解析失败，请检查文件格式和密码".into());
    }
    Ok(data)
}

fn date(line: &str) -> Option<u64> {
    let mut fields = line.split_once('=')?.1.split_whitespace();
    let month = fields.next()?;
    let month = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"
        .split_whitespace()
        .position(|m| m == month)? as u8
        + 1;
    let day = fields.next()?.parse().ok()?;
    let mut time = fields.next()?.split(':');
    let year = fields.next()?.parse().ok()?;
    if fields.next()? != "GMT" {
        return None;
    }
    Some(
        DateTime::new(
            year,
            month,
            day,
            time.next()?.parse().ok()?,
            time.next()?.parse().ok()?,
            time.next()?.parse().ok()?,
        )
        .ok()?
        .unix_duration()
        .as_secs(),
    )
}

fn pem_block(label: &str, bytes: &[u8]) -> Zeroizing<String> {
    let mut result = Zeroizing::new(format!("-----BEGIN {label}-----\n"));
    let data = Zeroizing::new(STANDARD.encode(bytes));
    for line in data.as_bytes().chunks(64) {
        result.push_str(std::str::from_utf8(line).unwrap());
        result.push('\n');
    }
    result.push_str(&format!("-----END {label}-----\n"));
    result
}

fn certificates(data: &[u8], profile: &mut Profile) -> Result<String> {
    let mut out = String::new();
    let mut add = |der: &[u8]| -> Result<()> {
        let result = openssl(&["x509", "-inform", "DER", "-noout", "-dates"], None, der)?;
        let mut dates = std::str::from_utf8(&result)
            .map_err(|_| "日期格式错误")?
            .lines();
        profile.start = profile
            .start
            .max(dates.next().and_then(date).ok_or("无法读取生效日期")?);
        profile.end = profile
            .end
            .min(dates.next().and_then(date).ok_or("无法读取过期日期")?);
        out.push_str(&pem_block("CERTIFICATE", der));
        Ok(())
    };
    if data.first() == Some(&0x30) {
        add(data)?
    } else {
        for cert in CertificateDer::pem_slice_iter(data) {
            add(&cert.map_err(|_| "证书格式无效")?)?;
        }
    }
    if out.is_empty() {
        return Err("未找到有效的 X.509 证书".into());
    }
    Ok(out)
}

impl Files {
    pub fn import(&self) -> Result<(Profile, Option<Secret>)> {
        if self.cert.is_none() && self.key.is_some() {
            return Err("请先选择客户端证书".into());
        }
        if self.cert.is_none() && self.ca.is_none() {
            return Err("请至少选择 CA 或客户端证书".into());
        }
        for path in [&self.ca, &self.cert, &self.key].into_iter().flatten() {
            let m = fs::metadata(path).map_err(|_| "无法读取证书文件")?;
            if !m.is_file() || m.len() > 1024 * 1024 {
                return Err("请选择不超过 1 MiB 的普通证书文件".into());
            }
        }
        let mut p = Profile {
            enabled: true,
            key_id: None,
            ca: String::new(),
            chain: String::new(),
            start: 0,
            end: u64::MAX,
            pool: Arc::default(),
        };
        let read = |path: &Path| {
            fs::read(path)
                .map(Zeroizing::new)
                .map_err(|_| "读取证书失败")
        };
        if let Some(path) = &self.ca {
            p.ca = certificates(&read(path)?, &mut p)?;
        }
        let mut key = None;
        if let Some(path) = &self.cert {
            if self.password.contains(['\n', '\r', '\0']) || self.password.len() > 512 {
                return Err("证书密码格式不支持".into());
            }
            let mut pass = Zeroizing::new(self.password.as_bytes().to_vec());
            pass.push(b'\n');
            let bundle = path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("p12") || s.eq_ignore_ascii_case("pfx"));
            let raw = if bundle {
                if self.key.is_some() {
                    return Err("PFX / P12 已包含私钥，请移除单独的私钥".into());
                }
                openssl(&["pkcs12", "-nodes", "-passin", "stdin"], Some(path), &pass)?
            } else {
                read(path)?
            };
            p.chain = certificates(&raw, &mut p)?;
            let material = if bundle {
                raw
            } else {
                openssl(
                    &["pkey", "-passin", "stdin"],
                    Some(self.key.as_ref().unwrap_or(path)),
                    &pass,
                )
                .map_err(|_| "请检查私钥文件和密码，或选择含私钥的 PEM".to_string())?
            };
            let mut input = material.as_slice();
            while let Some((kind, bytes)) = pem::from_buf(&mut input).map_err(|_| "私钥格式错误")?
            {
                let bytes = Zeroizing::new(bytes);
                let label = match kind {
                    SectionKind::PrivateKey => "PRIVATE KEY",
                    SectionKind::RsaPrivateKey => "RSA PRIVATE KEY",
                    SectionKind::EcPrivateKey => "EC PRIVATE KEY",
                    _ => continue,
                };
                if key.is_some() {
                    return Err("请选择只包含一份私钥的证书".into());
                }
                key = Some(Zeroizing::new(pem_block(label, &bytes).as_bytes().to_vec()));
            }
            if key.is_none() {
                return Err("缺少客户端私钥".into());
            }
            p.key_id = Some(id("tls"));
        }
        p.check_time()?;
        let client = p.build(key.as_deref().map(Vec::as_slice), None)?;
        p.pool.set(client).map_err(|_| "证书初始化失败")?;
        Ok((p, key))
    }
}

#[test]
fn certificate_matching_respects_host_port_and_scheme() {
    let wildcard = target("*.example.com").unwrap();
    let exact = target("https://API.example.com/hello").unwrap();
    assert_eq!(exact, "api.example.com:443");
    let profile = Profile {
        enabled: true,
        key_id: None,
        ca: String::new(),
        chain: String::new(),
        start: 0,
        end: u64::MAX,
        pool: Arc::default(),
    };
    let mut rules = Rules::from([(wildcard, profile.clone()), (exact.clone(), profile)]);
    rules.get_mut(&exact).unwrap().set_enabled(false);
    let find = |url: &str| lookup(&rules, &Url::parse(url).unwrap()).map(|(_, p)| p.enabled);
    assert_eq!(find("https://api.example.com/"), Some(false));
    assert_eq!(find("https://www.example.com:443"), Some(true));
    for url in [
        "http://www.example.com:443",
        "https://www.example.com:8443",
        "https://example.com",
        "https://a.b.example.com",
        "https://www.example.com.invalid",
    ] {
        assert_eq!(find(url), None);
    }
    for input in [
        "http://example.com",
        "*.com",
        "*.*.example.com",
        "https://user:pass@example.com",
    ] {
        assert!(target(input).is_err());
    }
}
