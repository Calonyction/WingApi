use super::*;
use crate::api::Http;
use serde_json::json;
use url::Url;

/// 单次运行授权，不进入项目、历史记录或自动化授权。
#[derive(Default, Clone)]
pub struct Permissions {
    pub proxy: Option<std::sync::Arc<wingapi_http::proxy::Route>>,
    pub origins: Vec<String>,
    pub project: String,
    pub vault: Vec<String>,
    pub iteration: usize,
    pub count: usize,
    pub nested: Option<std::sync::Arc<crate::postman::Nested>>,
    pub disabled: bool,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Call {
    Module {
        name: String,
    },
    Vault {
        op: String,
        name: String,
        value: Option<String>,
    },
    Run {
        id: String,
        variables: crate::api::Vars,
    },
    Http {
        url: String,
        method: String,
        body: String,
        mode: String,
        headers: Vec<Field>,
        parts: Vec<Field>,
    },
}

pub fn origin(raw: &str, grant: bool) -> Result<String> {
    let url = Url::parse(raw).map_err(|_| "子请求地址无效")?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || (grant && (url.path() != "/" || url.query().is_some() || url.fragment().is_some()))
    {
        return Err("子请求授权需填写完整来源，如 https://example.com".into());
    }
    Ok(url.origin().ascii_serialization())
}

impl Session {
    pub(super) fn dispatch(&mut self, input: &str) -> Result<String> {
        let call = serde_json::from_str::<Call>(input).map_err(|_| "脚本外部调用参数无效")?;
        let result = match call {
            Call::Module { name } if !self.permissions.disabled => {
                json!({"result":crate::postman::packages::load(&name)?})
            }
            Call::Vault { op, name, value }
                if !self.permissions.disabled && self.permissions.vault.contains(&name) =>
            {
                json!({"result":crate::postman::vault::access(&self.permissions.project,&name,&op,value.as_deref())?})
            }
            Call::Run { id, variables } if !self.permissions.disabled => {
                let nested = self
                    .permissions
                    .nested
                    .as_ref()
                    .ok_or("runRequest 需要授权当前集合和目标来源，不允许递归调用")?;
                json!({"result":nested.execute(&id,variables,&self.permissions)?})
            }
            Call::Module { .. } | Call::Run { .. } | Call::Vault { .. } => {
                return Err("未授权此脚本操作或对应的私密变量".into());
            }
            Call::Http {
                url,
                method,
                body,
                mode,
                headers,
                parts,
            } => {
                let target = origin(&url, false)?;
                if !self
                    .permissions
                    .origins
                    .iter()
                    .any(|g| origin(g.trim(), true).is_ok_and(|o| o == target))
                {
                    return Err("子请求来源未授权，请核对脚本后允许对应的 HTTP 来源".into());
                }
                let mode = match mode.as_str() {
                    "raw" => "raw",
                    "formdata" => "multipart",
                    "urlencoded" => "form",
                    _ => return Err("脚本子请求不支持上传文件或此正文类型".into()),
                };
                let mut request = Http {
                    method,
                    path: url,
                    mode: mode.into(),
                    body,
                    headers,
                    parts,
                    timeout_ms: 5000,
                    follow: false,
                    ..Default::default()
                };
                if request.has_files() || request.parts.iter().any(|p| p.kind == "file") {
                    return Err("脚本子请求不能上传文件".into());
                }
                wingapi_http::client::encode(&mut request)?;
                let rt = crate::http_runtime()?;
                let response = rt.block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(5),
                        wingapi_http::client::run_session(request, None, |_| {}, wingapi_http::session::Session {
                            proxy: self.permissions.proxy.clone(),
                            ..Default::default()
                        }),
                    )
                    .await
                });
                match response {
                    Ok(Ok(r)) => {
                        json!({"result":{"code":r.status,"headers":r.headers,"body":r.body,"incomplete":r.truncated||r.binary,"responseTime":r.elapsed_ms}})
                    }
                    _ => json!({"error":"子请求失败或超时"}),
                }
            }
        };
        Ok(result.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subrequests_require_exact_origin_and_never_read_files() {
        let mut s = Session::default();
        let mut msg = json!({"kind":"http","url":"http://127.0.0.1:1234","method":"POST","body":"","headers":[],"parts":[],"mode":"formdata"});
        assert!(s.dispatch(&msg.to_string()).is_err());
        s.permissions.origins.push("http://127.0.0.1:12345".into());
        assert!(s.dispatch(&msg.to_string()).is_err());
        s.permissions.origins.push("http://127.0.0.1:1234".into());
        msg["parts"] = json!([{"name":"x","type":"file","value":"x"}]);
        assert!(s.dispatch(&msg.to_string()).is_err());
        assert!(origin("file:///tmp", false).is_err());
        assert!(origin("https://example.com/path", true).is_err());
    }
}

#[cfg(test)]
#[test]
fn postman_vault_script_needs_a_named_grant() {
    let mut s = Session::default();
    let get = r#"{"kind":"vault","op":"get","name":"code"}"#;
    assert!(s.dispatch(get).is_err());
    s.permissions.project = "mock-vault".into();
    s.permissions.vault.push("code".into());
    s.dispatch(r#"{"kind":"vault","op":"set","name":"code","value":"test-only"}"#)
        .unwrap();
    assert_eq!(s.dispatch(get).unwrap(), r#"{"result":"test-only"}"#);
    s.dispatch(r#"{"kind":"vault","op":"unset","name":"code"}"#)
        .unwrap();
    assert_eq!(s.dispatch(get).unwrap(), r#"{"result":null}"#);
    s.permissions.disabled = true;
    assert!(s.dispatch(get).is_err());
}
