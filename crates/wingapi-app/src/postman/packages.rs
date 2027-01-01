//! 仅安装明确选择的单文件 CommonJS 包。运行时只读缓存，不启动包管理器。
use crate::{
    api::{Result, atomic, read_text},
    storage::state_dir,
};
use std::{
    fs,
    path::{Path, PathBuf},
};
const MAX: usize = 2 * 1024 * 1024;
fn dir() -> Result<PathBuf> {
    Ok(state_dir()
        .ok_or("没有本机状态目录")?
        .join("postman-packages"))
}
fn spec(input: &str) -> Result<(&str, Option<&str>)> {
    let raw = input.strip_prefix("npm:").unwrap_or(input);
    let (name, version) = match raw.rsplit_once('@') {
        Some((name, v)) if !name.is_empty() => (name, Some(v)),
        _ => (raw, None),
    };
    let part = |s: &str| {
        !s.is_empty()
            && !s.starts_with(['.', '-'])
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
    };
    if raw.len() > 160
        || !match name.strip_prefix('@') {
            Some(s) => s.split_once('/').is_some_and(|(a, b)| part(a) && part(b)),
            None => part(name),
        }
        || version.is_some_and(|v| {
            v.split('.').count() != 3
                || v.split('.')
                    .any(|n| n.parse::<u32>().is_err() || !n.bytes().all(|c| c.is_ascii_digit()))
        })
    {
        return Err("请输入 npm 包名和精确版本，例如 lodash@4.17.21".into());
    }
    Ok((name, version))
}
fn path(name: &str, version: &str) -> Result<PathBuf> {
    Ok(dir()?.join(format!("{}@{version}.js", name.replace('/', "+"))))
}
pub fn list() -> Result<Vec<String>> {
    let d = dir()?;
    if !d.exists() {
        return Ok(Vec::new());
    }
    if d.is_symlink() {
        return Err("依赖目录无效".into());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(d).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if let Some(s) = entry
            .file_name()
            .to_str()
            .and_then(|s| s.strip_suffix(".js"))
        {
            let name = s.replace('+', "/");
            if matches!(spec(&name), Ok((_, Some(_)))) {
                names.push(name)
            }
        }
        if names.len() > 256 {
            return Err("本机依赖过多，请检查缓存目录".into());
        }
    }
    names.sort();
    Ok(names)
}
pub fn remove(input: &str) -> Result<()> {
    let (name, ver) = spec(input)?;
    if dir()?.is_symlink() {
        return Err("依赖目录无效".into());
    }
    fs::remove_file(path(name, ver.ok_or("请指定版本")?)?).map_err(|e| e.to_string())
}
// macOS 的系统下载器沿用系统证书和网络设置，仅在用户点击安装时运行。
#[cfg(target_os = "macos")]
fn download(url: &str) -> Result<String> {
    let result = std::process::Command::new("/usr/bin/curl")
        .args([
            "--disable",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--max-time",
            "15",
            "--max-filesize",
            &MAX.to_string(),
            "--write-out",
            "%{http_code}",
            url,
        ])
        .output()
        .map_err(|_| "无法启动下载，请从本机安装")?;
    if !result.status.success() || !result.stdout.ends_with(b"200") {
        return Err("在线安装失败，请检查包名、版本与网络或选择本机文件".into());
    }
    let mut bytes = result.stdout;
    bytes.truncate(bytes.len() - 3);
    String::from_utf8(bytes).map_err(|_| "依赖必须是 UTF-8 源码".into())
}

#[cfg(not(target_os = "macos"))]
fn download(url: &str) -> Result<String> {
    crate::http_runtime()?
        .block_on(async {
            let client = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(15))
                .build()
                .map_err(|_| "无法创建下载连接")?;
            let mut resp = client
                .get(url)
                .send()
                .await
                .map_err(|_| "依赖下载失败，可从本机安装")?;
            if !resp.status().is_success() {
                return Err("无法获取该版本，请选择本机 CommonJS 文件");
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(|_| "依赖下载中断")? {
                if bytes.len() + chunk.len() > MAX {
                    return Err("单个依赖上限 2 MiB");
                }
                bytes.extend_from_slice(&chunk);
            }
            String::from_utf8(bytes).map_err(|_| "依赖必须是 UTF-8 源码")
        })
        .map_err(String::from)
}

pub fn install(input: &str, source: Option<&Path>) -> Result<()> {
    let (name, ver) = spec(input)?;
    let version = ver.ok_or("安装时请指定版本")?;
    let dest = path(name, version)?;
    if dir()?.is_symlink() || dest.exists() || dest.is_symlink() {
        return Err("依赖已安装或路径无效，请先移除旧包".into());
    }
    if list()?.len() >= 64 {
        return Err("最多缓存 64 个包，请先移除不使用的版本".into());
    }
    let js = if let Some(p) = source {
        if fs::metadata(p).map_err(|e| e.to_string())?.len() > MAX as u64 {
            return Err("单个依赖上限 2 MiB".into());
        }
        read_text(p)?
    } else {
        download(&format!("https://cdn.jsdelivr.net/npm/{name}@{version}"))?
    };
    if js.trim().is_empty() || js.len() > MAX || js.trim_start().starts_with('<') {
        return Err("依赖文件无效".into());
    }
    let rt = rquickjs::Runtime::new().map_err(|_| "无法检查依赖")?;
    rt.set_memory_limit(32 * 1024 * 1024);
    rt.set_max_stack_size(512 * 1024);
    let ctx = rquickjs::Context::full(&rt).map_err(|_| "无法检查依赖")?;
    ctx.with(|cx| {
        let compile: rquickjs::Function =
            cx.eval("(s)=>{new Function('module','exports','require',s)}")?;
        compile.call::<_, ()>((js.as_str(),))
    })
    .map_err(|_| "无法编译，请选择单文件 CommonJS 或 UMD 包")?;
    atomic(&dest, &js)
}
pub(crate) fn load(input: &str) -> Result<String> {
    let (name, ver) = spec(input)?;
    let chosen = match ver {
        Some(version) => path(name, version)?,
        None => {
            let versions = list()?;
            let mut candidates = versions
                .iter()
                .filter(|v| v.rsplit_once('@').is_some_and(|(n, _)| n == name));
            let found = candidates
                .next()
                .ok_or_else(|| format!("缺少脚本依赖 {name}，请在 Postman 扩展中安装"))?;
            if candidates.next().is_some() {
                return Err("已安装多个版本，请在脚本中明确版本".into());
            }
            path(name, found.rsplit_once('@').unwrap().1)?
        }
    };
    if dir()?.is_symlink()
        || fs::symlink_metadata(&chosen)
            .map_err(|_| format!("未安装 {input}"))?
            .len()
            > MAX as u64
    {
        return Err("依赖文件无效".into());
    }
    read_text(&chosen)
}
