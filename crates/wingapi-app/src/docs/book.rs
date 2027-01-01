//! 站点只维护公开目录和双语标题，接口定义与调试值不写入大纲。
use crate::api::{
    Item, Result, Workspace,
    api_docs::{self, Block},
    document_source::{Version, file_version, read_file},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub en: String,
}
impl Entry {
    pub fn name(&self, en: bool) -> &str {
        if en && !self.en.trim().is_empty() {
            &self.en
        } else {
            &self.title
        }
    }
    pub fn file(&self, en: bool) -> String {
        format!(
            "docs/{}{}/{}.md",
            if en { "en/" } else { "" },
            if self.kind == "api" { "api" } else { "guides" },
            self.id
        )
    }
    pub fn api(d: &Item) -> Self {
        Self {
            id: d.id.clone(),
            kind: "api".into(),
            title: d.name.clone(),
            en: String::new(),
        }
    }
    pub fn item(&self, ws: &Workspace) -> Result<Item> {
        if self.kind == "api" {
            let d = ws.read_item(&self.id)?;
            if d.id != self.id || d.deleted || d.kind != "Operation" {
                return Err(format!("无效接口 · {}", self.id));
            }
            Ok(d)
        } else if self.kind == "page" {
            let mut d = Item::new(&self.title, "GET", "");
            d.id = self.id.clone();
            Ok(d)
        } else {
            Err("请选择页面或接口".into())
        }
    }
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub en: String,
    pub entries: Vec<Entry>,
    #[serde(skip)]
    pub original: Option<String>,
}
fn digest(text: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, text).as_ref()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn version(ws: &Workspace, file: &str, raw: &Option<String>) -> String {
    digest(&serde_json::to_vec(&(ws.branch(), &ws.manifest.id, file, raw)).unwrap())
}
pub fn sites(ws: &Workspace) -> Result<Vec<String>> {
    let mut out = vec!["main".to_owned()];
    let dir = ws.root.join("docs/sites");
    if dir.is_symlink() || ws.root.join("docs").is_symlink() {
        return Err("文档路径不支持符号链接".into());
    }
    if dir.try_exists().map_err(|e| e.to_string())? {
        for e in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
            let file = e.map_err(|e| e.to_string())?.file_name();
            if let Some(k) = file.to_str().and_then(|s| s.strip_suffix(".json"))
                && k != "main"
                && api_docs::valid_id(k)
            {
                out.push(k.into())
            }
        }
    }
    out[1..].sort();
    Ok(out)
}
impl Outline {
    pub fn new(id: &str, title: &str) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            en: String::new(),
            original: None,
            entries: vec![Entry {
                id: if id == "main" {
                    "index".into()
                } else {
                    crate::api::id("page")
                },
                kind: "page".into(),
                title: "简介".into(),
                en: "Introduction".into(),
            }],
        }
    }
    pub fn file(&self) -> String {
        format!("docs/sites/{}.json", self.id)
    }
    pub fn load(ws: &Workspace, id: &str) -> Result<Self> {
        let file = format!("docs/sites/{id}.json");
        let Some(raw) = read_file(&ws.root, &file)? else {
            if id != "main" {
                return Err("站点不存在".into());
            }
            return Ok(Self::new(id, &ws.manifest.name));
        };
        let mut t: Self = serde_json::from_str(&raw).map_err(|e| format!("{file} · {e}"))?;
        if t.id != id {
            return Err("站点 ID 不匹配".into());
        }
        t.validate()?;
        t.original = Some(raw);
        Ok(t)
    }
    pub fn revision(&self, ws: &Workspace) -> String {
        version(ws, &self.file(), &self.original)
    }
    pub fn validate(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        if self.title.trim().is_empty() || !api_docs::valid_id(&self.id) {
            return Err("无效站点".into());
        }
        for e in &self.entries {
            if !matches!(e.kind.as_str(), "chapter" | "page" | "api")
                || e.title.trim().is_empty()
                || !api_docs::valid_id(&e.id)
                || !ids.insert(e.id.to_ascii_lowercase())
            {
                return Err(format!("无效或重复的条目 · {}", e.id));
            }
        }
        Ok(())
    }
    pub fn validate_apis(&self, ws: &Workspace) -> Result<()> {
        self.validate()?;
        let ids: BTreeSet<_> = ws
            .items
            .iter()
            .filter(|i| !i.deleted && i.kind == "Operation")
            .map(|d| d.id.as_str())
            .collect();
        for e in &self.entries {
            if e.kind == "api" && !ids.contains(e.id.as_str()) {
                return Err(format!("找不到接口 · {}", e.id));
            }
        }
        Ok(())
    }
    pub fn save(&mut self, ws: &Workspace) -> Result<()> {
        self.validate_apis(ws)?;
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())? + "\n";
        ws.save_document(&self.file(), self.original.as_deref(), &body, None)?;
        self.original = Some(body);
        Ok(())
    }
    pub fn entry(&self, id: &str) -> Result<&Entry> {
        self.entries
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| format!("站点中没有此页面 · {id}"))
    }
    pub fn references(&self, blocks: &[Block]) -> Result<()> {
        for block in blocks {
            if let Some(id) = reference(block)
                && self.entry(id)?.kind != "api"
            {
                return Err(format!("无效接口引用 · {id}"));
            }
        }
        Ok(())
    }
}

pub fn reference(block: &Block) -> Option<&str> {
    let Block::Text(t) = block else { return None };
    t.strip_prefix("<Api ref=\"")?
        .strip_suffix("/>")?
        .trim_end()
        .strip_suffix('"')
}
pub fn public_path(url: &str) -> &str {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    if let Some((scheme, rest)) = path.split_once("://")
        && !scheme.contains('/')
    {
        rest.find('/').map_or("/", |i| &rest[i..])
    } else {
        path
    }
}

// 译文记录所依据的中文版本，重新保存前同时检查译文与原文。
pub struct Page {
    pub entry: Entry,
    pub item: Item,
    pub en: bool,
    pub source: String,
    pub text: String,
    pub exists: bool,
    pub stale: bool,
    pub version: String,
    raw: Option<String>,
    zh: Option<String>,
    base: String,
}
fn translation(text: &str) -> (Option<&str>, &str) {
    text.strip_prefix("<!-- wingapi-source:")
        .and_then(|s| s.split_once(" -->\n"))
        .map_or((None, text), |(hash, body)| (Some(hash), body))
}

impl Page {
    pub fn load(ws: &Workspace, e: &Entry, en: bool) -> Result<Self> {
        let item = e.item(ws)?;
        let models = ws.doc_models(&item)?;
        Self::from_item(ws, e, item, en, &models)
    }
    fn from_item(
        ws: &Workspace,
        e: &Entry,
        item: Item,
        en: bool,
        models: &BTreeMap<String, Value>,
    ) -> Result<Self> {
        let zh = read_file(&ws.root, &e.file(false))?;
        let source = zh.clone().unwrap_or_else(|| generate(e, &item, false));
        let raw = if en {
            read_file(&ws.root, &e.file(true))?
        } else {
            zh.clone()
        };
        let exists = raw.is_some();
        let base = digest(source.as_bytes());
        let mut stale = false;
        let text = if en {
            if let Some(s) = &raw {
                let (hash, body) = translation(s);
                stale = hash != Some(base.as_str());
                body.to_owned()
            } else {
                generate(e, &item, true)
            }
        } else {
            source.clone()
        };
        let refs: Vec<_> = item
            .responses
            .iter()
            .filter_map(|r| r["modelRef"].as_str().and_then(|k| models.get(k)))
            .collect();
        let contract = if e.kind == "api" { Some(&item) } else { None };
        let version = digest(
            &serde_json::to_vec(&(version(ws, &e.file(en), &raw), &base, contract, refs))
                .map_err(|e| e.to_string())?,
        );
        Ok(Self {
            entry: e.clone(),
            item,
            en,
            source,
            text,
            exists,
            stale,
            version,
            raw,
            zh,
            base,
        })
    }
    pub fn store(&self, ws: &Workspace, text: &str) -> Result<()> {
        let zh_path = self.entry.file(false);
        let payload = if self.en {
            format!("<!-- wingapi-source:{} -->\n{text}", self.base)
        } else {
            text.into()
        };
        ws.save_document(
            &self.entry.file(self.en),
            self.raw.as_deref(),
            &payload,
            self.en.then_some((zh_path.as_str(), self.zh.as_deref())),
        )
    }
}
pub fn generate(e: &Entry, item: &Item, en: bool) -> String {
    if e.kind == "api" {
        api_docs::generate(item, en)
    } else {
        format!("# {}\n\n", e.name(en))
    }
}

// 缓存只含目录元数据、依赖和文件版本，正文由调用方分片存储。
struct CachedPage {
    entry: Entry,
    versions: [Option<Version>; 3],
    dependencies: Vec<String>,
    refs: Vec<String>,
    summary: Value,
    key: String,
}

#[derive(Default)]
pub struct Cache {
    pages: BTreeMap<String, std::sync::Arc<CachedPage>>,
    models: BTreeMap<String, String>,
}

pub struct Publication {
    pub html: String,
    pub keys: Vec<String>,
    pub cache: Cache,
    pub parsed: usize,
}

pub fn compile(
    ws: &Workspace,
    site: &Outline,
    previous: Option<&Cache>,
    mut write: impl FnMut(&str, Option<&[u8]>) -> Result<()>,
) -> Result<Publication> {
    site.validate()?;
    if !site.entries.iter().any(|e| e.kind != "chapter") {
        return Err("请先添加页面或接口".into());
    }
    let public: BTreeSet<_> = site
        .entries
        .iter()
        .filter(|e| e.kind == "api")
        .map(|e| e.id.as_str())
        .collect();
    let models = if public.is_empty() {
        BTreeMap::new()
    } else {
        ws.models()?
    };
    let mut cache = Cache::default();
    for (id, m) in &models {
        cache
            .models
            .insert(id.clone(), digest(&serde_json::to_vec(m).unwrap()));
    }
    let mut pages = Vec::with_capacity(site.entries.len());
    let mut keys = Vec::new();
    let mut parsed = 0;
    for e in &site.entries {
        if e.kind == "chapter" {
            pages.push(json!({"entry":e}));
            continue;
        }
        let request = if e.kind == "api" {
            Some(ws.document_request(&e.id)?)
        } else {
            None
        };
        let versions = [
            request.as_ref().map(|r| r.version.clone()),
            file_version(&ws.root, &e.file(false))?,
            file_version(&ws.root, &e.file(true))?,
        ];
        let saved = previous.and_then(|old| {
            let page = old.pages.get(&e.id)?;
            (page.entry == *e
                && page.versions == versions
                && page
                    .dependencies
                    .iter()
                    .all(|k| old.models.get(k) == cache.models.get(k)))
            .then(|| page.clone())
        });
        let page = if let Some(page) = saved {
            write(&page.key, None)?;
            page
        } else {
            parsed += 1;
            let mut summary = json!({"entry":e});
            let item = if let Some(r) = request {
                let d = r.read()?;
                if d.id != e.id || d.deleted || d.kind != "Operation" {
                    return Err(format!("无效接口 · {}", e.id));
                }
                summary["method"] = json!(d.request.method);
                summary["path"] = json!(public_path(&d.request.path));
                d
            } else {
                e.item(ws)?
            };
            let dependencies = item
                .responses
                .iter()
                .filter_map(|r| r["modelRef"].as_str().map(str::to_owned))
                .collect();
            let mut refs = Vec::new();
            let mut fields = BTreeSet::new();
            let mut detail = json!({});
            let zh = read_file(&ws.root, &e.file(false))?;
            let en = read_file(&ws.root, &e.file(true))?;
            for (lang, text) in [
                (
                    "zh",
                    Some(zh.clone().unwrap_or_else(|| generate(e, &item, false))),
                ),
                (
                    "en",
                    match en {
                        Some(text) => Some(translation(&text).1.to_string()),
                        None if zh.is_some() || (e.kind == "page" && e.en.is_empty()) => None,
                        None => Some(generate(e, &item, true)),
                    },
                ),
            ] {
                let Some(text) = text else { continue };
                let blocks = api_docs::parse(&text, &item, &models)
                    .map_err(|err| format!("{} · {err}", e.title))?;
                for b in &blocks {
                    if let Some(id) = reference(b) {
                        refs.push(id.to_owned())
                    }
                    if let Block::Fields(rows) = b {
                        fields.extend(rows.iter().map(|r| r.name.clone()))
                    }
                }
                detail[lang] = json!({"text":text,"blocks":blocks});
            }
            if versions[1] != file_version(&ws.root, &e.file(false))?
                || versions[2] != file_version(&ws.root, &e.file(true))?
            {
                return Err("文档已变化，请重新生成".into());
            }
            summary["fields"] = json!(fields);
            let bytes = serde_json::to_vec(&detail).map_err(|e| e.to_string())?;
            let key = digest(&bytes);
            write(&key, Some(&bytes))?;
            std::sync::Arc::new(CachedPage {
                entry: e.clone(),
                versions,
                dependencies,
                refs,
                summary,
                key,
            })
        };
        for id in &page.refs {
            if !public.contains(id.as_str()) {
                return Err(format!("{} · 无效接口引用 · {id}", e.title));
            }
        }
        let mut summary = page.summary.clone();
        summary["key"] = json!(page.key);
        summary["part"] = json!(keys.len());
        keys.push(page.key.clone());
        pages.push(summary);
        cache.pages.insert(e.id.clone(), page);
    }
    ws.current("")?;
    if read_file(&ws.root, &site.file())? != site.original {
        return Err("站点大纲已变化，请重新加载".into());
    }
    let data = json!({"title":site.title,"en":site.en,"pages":pages})
        .to_string()
        .replace('<', "\\u003c");
    let html = include_str!("book.html").replace("__WINGAPI_SITE__", &data);
    Ok(Publication {
        html,
        keys,
        cache,
        parsed,
    })
}

pub fn build(ws: &Workspace, site: &Outline) -> Result<String> {
    use std::fmt::Write;
    let mut parts = String::new();
    let mut i = 0;
    let result = compile(ws, site, None, |_, data| {
        let data = std::str::from_utf8(data.ok_or("缺少页面")?)
            .map_err(|e| e.to_string())?
            .replace('<', "\\u003c");
        write!(
            parts,
            r#"<script type="application/json" id="d{i}">{data}</script>"#
        )
        .unwrap();
        if parts.len() > 64 * 1024 * 1024 {
            return Err("站点过大，请使用静态站点导出".into());
        }
        i += 1;
        Ok(())
    })?;
    Ok(result.html.replacen("<!--WINGAPI_DETAILS-->", &parts, 1))
}

pub fn export(path: &Path, html: &str) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{} · {e}", path.display()))?;
    file.write_all(html.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())
}
