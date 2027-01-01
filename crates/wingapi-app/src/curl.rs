//! 只解析 cURL 的参数，不启动 shell，也不读取命令中的文件。
use wingapi_domain::api::*;

fn words(input: &str) -> Result<Vec<String>> {
    let text = input.trim().replace("\r\n", "\n");
    let mut chars = text.char_indices().peekable();
    let (mut q, mut ansi, mut active) = ('\0', false, false);
    let mut buf = String::new();
    let mut out = vec![];
    while let Some((pos, c)) = chars.next() {
        if c == '\\' && (q != '\'' || ansi) {
            let (_, n) = chars.next().ok_or("末尾缺少转义字符")?;
            if n == '\n' {
                continue;
            }
            if ansi {
                buf.push(match n {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '\\' | '\"' | '\'' => n,
                    _ => return Err(format!("第 {} 字节不支持该转义", pos + 1)),
                });
            } else {
                if q == '"' && !matches!(n, '"' | '\\' | '$' | '`') {
                    buf.push('\\')
                }
                buf.push(n);
            }
            active = true;
            continue;
        }
        if q != '\''
            && (c == '`'
                || (c == '$'
                    && chars.peek().is_some_and(|(_, x)| {
                        matches!(x, '(' | '{') || x.is_alphabetic() || *x == '_'
                    })))
        {
            return Err("不执行命令替换或 shell 变量，请直接粘贴请求值".into());
        }
        if q != '\0' {
            if c == q {
                q = '\0';
                ansi = false
            } else {
                buf.push(c)
            }
            continue;
        }
        if c == '$' && chars.peek().is_some_and(|(_, x)| *x == '\'') {
            ansi = true;
            q = '\'';
            chars.next();
            active = true;
            continue;
        }
        if matches!(c, '\'' | '"') {
            q = c;
            active = true;
            continue;
        }
        if matches!(c, '|' | ';' | '&' | '<' | '>' | '\n') {
            return Err(format!(
                "第 {} 字节出现命令分隔符，请只粘贴一条 cURL，网址加引号",
                pos + 1
            ));
        }
        if c.is_whitespace() {
            if active {
                out.push(std::mem::take(&mut buf));
                active = false
            }
        } else {
            buf.push(c);
            active = true
        }
    }
    if q != '\0' {
        return Err("引号未闭合".into());
    }
    if active {
        out.push(buf)
    }
    Ok(out)
}
pub fn looks_like(s: &str) -> bool {
    matches!(
        s.split_whitespace().next(),
        Some("curl" | "curl.exe" | "/usr/bin/curl")
    )
}
pub fn parse(text: &str) -> Result<Item> {
    if !looks_like(text) {
        return Err("请粘贴以 curl 开头的命令".into());
    }
    let args = words(text)?;
    let mut it = args.into_iter().skip(1);
    let mut d = Item::new("临时请求", "GET", "");
    let h = &mut d.request;
    let (mut explicit, mut to_query, mut json) = (false, false, false);
    let mut data = vec![];
    while let Some(word) = it.next() {
        let (k, v) = if word.starts_with("--") {
            word.split_once('=')
                .map_or((word.as_str(), None), |(k, v)| (k, Some(v)))
        } else if word.len() > 2
            && ["-X", "-H", "-d", "-u", "-A", "-b", "-e", "-F"]
                .iter()
                .any(|p| word.starts_with(p))
        {
            (&word[..2], Some(&word[2..]))
        } else {
            (word.as_str(), None)
        };
        let mut take = || {
            v.map(String::from)
                .or_else(|| it.next())
                .ok_or_else(|| format!("{k} 缺少参数"))
        };
        let nofile = |s: String| {
            if s.starts_with('@') {
                Err("导入不会读取文件，请在编辑器重新选择文件")
            } else {
                Ok(s)
            }
        };
        match k {
            "-X" | "--request" => {
                h.method = take()?;
                explicit = true
            }
            "-I" | "--head" => {
                h.method = "HEAD".into();
                explicit = true
            }
            "-G" | "--get" => to_query = true,
            "-L" | "--location" => h.follow = true,
            "-b" | "--cookie" => {
                let v = take()?;
                if !v.contains('=') {
                    return Err("不读取 Cookie 文件".into());
                }
                h.headers.push(Field::new("Cookie", v))
            }
            "-H" | "--header" => {
                let v = nofile(take()?)?;
                let (key, val) = v.split_once(':').ok_or("请求头格式为 名称: 值")?;
                h.headers.push(Field::new(key.trim(), val.trim_start()))
            }
            "-u" | "--user" => {
                let a = take()?;
                let (name, value) = a.split_once(':').ok_or("Basic 认证需要 用户名:密码")?;
                h.auth = Auth {
                    kind: "basic".into(),
                    name: name.into(),
                    value: value.into(),
                    ..Default::default()
                }
            }
            "--oauth2-bearer" => {
                h.auth = Auth {
                    kind: "bearer".into(),
                    value: take()?,
                    ..Default::default()
                }
            }
            "-A" | "--user-agent" => h.headers.push(Field::new("User-Agent", take()?)),
            "-e" | "--referer" => h.headers.push(Field::new("Referer", take()?)),
            "--max-time" | "-m" => {
                let seconds: f64 = take()?.parse().map_err(|_| "超时秒数不正确")?;
                if !seconds.is_finite() || seconds < 0. || (seconds > 0. && seconds < 0.001) {
                    return Err("超时秒数不正确".into());
                }
                h.timeout_ms = (seconds * 1000.) as u64
            }
            "-d" | "--data" | "--data-ascii" | "--data-binary" | "--json" | "--data-raw" => {
                let s = take()?;
                data.push(if k == "--data-raw" { s } else { nofile(s)? });
                json |= k == "--json"
            }
            "--data-urlencode" => {
                let v = nofile(take()?)?;
                let (n, val) = v.split_once('=').unwrap_or(("", v.as_str()));
                if n.contains('@') || (!v.contains('=') && v.contains('@')) {
                    return Err("不能从文件导入参数".into());
                }
                let enc = url::form_urlencoded::byte_serialize(val.as_bytes())
                    .collect::<String>()
                    .replace('+', "%20");
                data.push(if n.is_empty() {
                    enc
                } else {
                    format!("{n}={enc}")
                })
            }
            "-F" | "--form" | "--form-string" => {
                let v = take()?;
                let (n, val) = v.split_once('=').ok_or("表单项缺少等号")?;
                if k != "--form-string" && val.starts_with(['@', '<']) {
                    return Err("不自动读取上传文件，请在编辑器选择文件".into());
                }
                h.mode = "multipart".into();
                h.parts.push(Field::new(n, val))
            }
            "--compressed" | "--silent" | "--show-error" | "--verbose" | "--include" | "--fail"
            | "--fail-with-body" | "--globoff" | "--progress-bar" => {}
            "--insecure" | "-k" => return Err("不允许从 cURL 关闭证书验证，请去掉 -k".into()),
            a if a.starts_with('-')
                && a.len() > 1
                && a[1..].chars().all(|c| "sSvifgL".contains(c)) =>
            {
                h.follow |= a.contains('L')
            }
            "--url" => {
                if !h.path.is_empty() {
                    return Err("每次只导入一个网址".into());
                }
                h.path = take()?
            }
            a if a.starts_with('-') => return Err(format!("暂不支持 cURL 参数 {a}")),
            _ => {
                if !h.path.is_empty() {
                    return Err("每次只导入一个网址".into());
                }
                h.path = word
            }
        }
    }
    if !h.path.starts_with("http://")
        && !h.path.starts_with("https://")
        && !h.path.starts_with("{{")
    {
        return Err("缺少 HTTP 或 HTTPS 地址".into());
    }
    if !h.parts.is_empty() && (!data.is_empty() || to_query) {
        return Err("multipart 不能与 -d 或 -G 混用".into());
    }
    if !explicit && (!data.is_empty() || !h.parts.is_empty()) && !to_query {
        h.method = "POST".into()
    }
    if !data.is_empty() {
        let body = data.join(if json { "" } else { "&" });
        if to_query {
            if h.path.contains('#') {
                return Err("请移除网址的片段后再使用 -G".into());
            }
            h.path.push(if h.path.contains('?') { '&' } else { '?' });
            h.path.push_str(&body)
        } else {
            h.body = body;
            h.mode = "raw".into();
            if !h
                .headers
                .iter()
                .any(|f| f.name.eq_ignore_ascii_case("content-type"))
            {
                h.mode = if json { "json" } else { "form" }.into()
            }
            if h.headers.iter().any(|f| {
                f.name.eq_ignore_ascii_case("content-type")
                    && f.value.to_lowercase().contains("json")
            }) {
                h.mode = "json".into()
            }
            if json
                && !h
                    .headers
                    .iter()
                    .any(|f| f.name.eq_ignore_ascii_case("accept"))
            {
                h.headers.push(Field::new("Accept", "application/json"))
            }
        }
    }
    d.name = url::Url::parse(&h.path)
        .ok()
        .and_then(|u| {
            u.path_segments()?
                .rfind(|s| !s.is_empty())
                .map(String::from)
        })
        .unwrap_or_else(|| "cURL 请求".into());
    Ok(d)
}
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
pub fn export(h: &Http) -> Result<String> {
    if h.has_files() {
        return Err("文件请求不复制本机文件路径".into());
    }
    let mut cmd = format!("curl -X {} {}", quote(&h.method), quote(&h.path));
    if h.follow {
        cmd.push_str(" -L")
    }
    for f in h.headers.iter().filter(|x| x.enabled) {
        cmd.push_str(&format!(
            " \\\n  -H {}",
            quote(&format!("{}: {}", f.name, f.value))
        ));
    }
    if h.mode == "multipart" {
        for p in h.parts.iter().filter(|p| p.enabled) {
            cmd.push_str(&format!(
                " \\\n  --form-string {}",
                quote(&format!("{}={}", p.name, p.value))
            ))
        }
    } else if !h.body.is_empty() || !h.mode.is_empty() {
        cmd.push_str(&format!(" \\\n  --data-raw {}", quote(&h.body)))
    }
    Ok(cmd)
}
