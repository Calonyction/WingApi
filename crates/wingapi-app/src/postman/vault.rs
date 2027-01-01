//! 私密变量按项目存入系统凭据库，普通变量不授予访问权。
use crate::api::Result;
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.contains(['{', '}', ':'])
        && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn access(project: &str, name: &str, op: &str, value: Option<&str>) -> Result<Option<String>> {
    if project.is_empty() || !valid_name(name) || value.is_some_and(|s| s.len() > 16 * 1024) {
        return Err("Vault 名称或值无效".into());
    }
    backend(&format!("{project}:{name}"), op, value)
}
#[cfg(all(target_os = "macos", not(test)))]
fn backend(key: &str, op: &str, value: Option<&str>) -> Result<Option<String>> {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };
    const SERVICE: &str = "WingApi · Postman Vault";
    match op {
        "get" => match get_generic_password(SERVICE, key) {
            Ok(bytes) => Ok(Some(
                String::from_utf8(bytes).map_err(|_| "Vault 值格式错误")?,
            )),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(_) => Err("Vault 读取失败，请检查钥匙串授权".into()),
        },
        "set" => set_generic_password(SERVICE, key, value.ok_or("缺少 Vault 值")?.as_bytes())
            .map(|_| None)
            .map_err(|_| "Vault 写入失败".into()),
        "unset" => match delete_generic_password(SERVICE, key) {
            Ok(()) => Ok(None),
            Err(e) if e.code() == -25300 => Ok(None),
            Err(_) => Err("Vault 删除失败".into()),
        },
        _ => Err("Vault 操作无效".into()),
    }
}
#[cfg(all(target_os = "windows", not(test)))]
fn backend(key: &str, op: &str, value: Option<&str>) -> Result<Option<String>> {
    use keyring_core::{Error, api::CredentialStoreApi};
    use std::collections::HashMap;
    use windows_native_keyring_store::Store;

    // Windows 凭据目标不区分大小写。摘要保留键名的区分，Local 限制凭据在本机使用。
    let options = HashMap::from([("persistence", "Local")]);
    let entry = Store::new()
        .and_then(|s| s.build("WingApi.Vault", &crate::compat::hash(key), Some(&options)))
        .map_err(|_| "无法打开 Windows 凭据管理器")?;
    match op {
        "get" => match entry.get_secret() {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| "Vault 值格式错误".into()),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err("无法读取 Windows 凭据".into()),
        },
        "set" => entry
            .set_secret(value.ok_or("缺少 Vault 值")?.as_bytes())
            .map(|_| None)
            .map_err(|e| match e {
                Error::TooLong(_, _) => "Windows 私密变量值不能超过 2560 字节".into(),
                _ => "无法保存 Windows 凭据".into(),
            }),
        "unset" => match entry.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(None),
            Err(_) => Err("无法删除 Windows 凭据".into()),
        },
        _ => Err("Vault 操作无效".into()),
    }
}

#[cfg(all(target_os = "linux", not(test)))]
fn backend(key: &str, op: &str, value: Option<&str>) -> Result<Option<String>> {
    use secret_service::{EncryptionType, blocking::SecretService};
    use std::collections::HashMap;

    // 只用默认密钥环和加密会话。服务不可用或已锁定时不回退到文件。
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|_| "无法连接 Secret Service，请检查桌面密钥环和 D-Bus 会话")?;
    let collection = service
        .get_default_collection()
        .map_err(|_| "请先设置默认密钥环")?;
    collection
        .ensure_unlocked()
        .map_err(|_| "请先解锁默认密钥环")?;
    let id = crate::compat::hash(key);
    let attrs = HashMap::from([("application", "WingApi.Vault"), ("account", id.as_str())]);
    if op == "set" {
        collection
            .create_item(
                "WingApi Vault",
                attrs,
                value.ok_or("缺少 Vault 值")?.as_bytes(),
                true,
                "text/plain",
            )
            .map_err(|_| "无法保存到系统密钥环")?;
        return Ok(None);
    }
    let items = collection
        .search_items(attrs)
        .map_err(|_| "无法查询系统密钥环")?;
    let item = match items.as_slice() {
        [] => return Ok(None),
        [item] => item,
        _ => return Err("密钥环中存在重复条目".into()),
    };
    match op {
        "get" => {
            let bytes = item.get_secret().map_err(|_| "无法读取系统密钥环")?;
            String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| "Vault 值格式错误".into())
        }
        "unset" => item
            .delete()
            .map(|_| None)
            .map_err(|_| "无法删除密钥环条目".into()),
        _ => Err("Vault 操作无效".into()),
    }
}

#[cfg(all(
    not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
    not(test)
))]
fn backend(_: &str, _: &str, _: Option<&str>) -> Result<Option<String>> {
    Err("此平台不支持私密变量".into())
}
#[cfg(test)]
fn backend(key: &str, op: &str, value: Option<&str>) -> Result<Option<String>> {
    use std::{collections::BTreeMap, sync::Mutex};
    static TEST: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let mut store = TEST.lock().unwrap();
    match op {
        "get" => return Ok(store.get(key).cloned()),
        "set" => {
            store.insert(key.into(), value.unwrap().into());
        }
        "unset" => {
            store.remove(key);
        }
        _ => return Err("Vault 操作无效".into()),
    }
    Ok(None)
}
fn fields(h: &crate::api::Http) -> impl Iterator<Item = &String> {
    [&h.path, &h.body, &h.auth.value, &h.auth.name]
        .into_iter()
        .chain(h.params.values())
        .chain(
            h.headers
                .iter()
                .chain(&h.query)
                .chain(&h.parts)
                .chain(&h.cookies)
                .map(|f| &f.value),
        )
}

pub fn referenced(h: &crate::api::Http) -> bool {
    fields(h).any(|v| v.contains("vault:"))
}

// 仅用于界面提示，不访问凭据库，不自动授予访问权。
pub fn referenced_keys(h: &crate::api::Http) -> impl Iterator<Item = &str> {
    fields(h)
        .flat_map(|field| field.split("{{").skip(1))
        .filter_map(|part| {
            let key = part.split_once("}}")?.0.trim().strip_prefix("vault:")?;
            valid_name(key).then_some(key)
        })
}

#[cfg(test)]
#[test]
fn vault_is_scoped_and_requires_explicit_consent() {
    use crate::{api::*, scripts::Permissions};
    let m = Manifest::new("Demo");
    let mut item = Item::new("Read", "GET", "https://example.org");
    item.request
        .headers
        .push(Field::new("X-Test", "{{vault:demo}}"));
    assert_eq!(referenced_keys(&item.request).collect::<Vec<_>>(), ["demo"]);
    let ctx = Context::default();
    access("one", "demo", "set", Some("sample-only")).unwrap();
    assert!(access("two", "demo", "get", None).unwrap().is_none());
    assert!(prepare(&m, &item, &ctx).is_err());
    let grants = Permissions {
        project: "one".into(),
        vault: vec!["demo".into()],
        ..Default::default()
    };
    let plan = prepare_with_permissions(&m, &item, &ctx, false, grants).unwrap();
    assert_eq!(plan.http.headers[0].value, "sample-only");
    assert!(!plan.curl(true).unwrap().contains("sample-only"));
    access("one", "demo", "unset", None).unwrap();
    assert!(access("one", "demo", "get", None).unwrap().is_none());
}
