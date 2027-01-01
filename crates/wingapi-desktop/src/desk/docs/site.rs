//! 目录常驻内存，详情按内容去重并写入匿名临时文件，避免保留工作区和整棵 JSON 树。
use super::*;
use document_source::{Document, Source, Version};
use flate2::{Compression, write::GzEncoder};
use ring::digest::{SHA256, digest};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufWriter, Seek, SeekFrom},
    sync::Mutex,
};

fn schema(v: &Value) -> Value {
    let mut out = json!({});
    for k in ["type", "format", "$ref", "required"] {
        if !v[k].is_null() {
            out[k] = v[k].clone()
        }
    }
    if let Some(fields) = v["properties"].as_object() {
        for (k, field) in fields {
            out["properties"][k] = schema(field)
        }
    }
    if v["items"].is_object() {
        out["items"] = schema(&v["items"]);
    }
    out
}

pub(super) fn public_path(h: &Http) -> &str {
    let path = h.path.split(['?', '#']).next().unwrap_or_default();
    if let Some((scheme, rest)) = path.split_once("://")
        && !scheme.contains('/')
    {
        rest.find('/').map_or("/", |i| &rest[i..])
    } else {
        path
    }
}

fn detail(d: &Item, models: &BTreeMap<String, Value>) -> Value {
    let h = &d.request;
    let mut fields = Vec::new();
    for key in h.params.keys() {
        fields.push(json!(["Path", key, h.param_types.get(key), true]));
    }
    for (location, rows) in [
        ("Query", &h.query),
        ("Header", &h.headers),
        ("Cookie", &h.cookies),
        ("Form", &h.parts),
    ] {
        for f in rows.iter().filter(|f| f.enabled) {
            fields.push(json!([location, f.name, f.kind, f.required]));
        }
    }
    let mut responses = Vec::new();
    for r in &d.responses {
        let model = r["modelRef"]
            .as_str()
            .and_then(|id| models.get(id))
            .or_else(|| r.get("schema"))
            .unwrap_or(&r["jsonSchema"]);
        responses.push(json!({"status":r["status"],"media":r["mediaType"],"schema":schema(model)}));
        if let Some(content) = r["content"].as_object() {
            for (mime, body) in content {
                responses.push(
                    json!({"status":r["status"],"media":mime,"schema":schema(&body["schema"])}),
                );
            }
        }
    }
    json!({"description":d.description, "fields":fields, "mode":h.mode,
        "request":schema(&d.request_schema), "responses":responses})
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn hash(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(64);
    for byte in digest(&SHA256, bytes).as_ref() {
        use std::fmt::Write;
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

struct Summary {
    markdown: Option<Version>,
    name: String,
    folder: String,
    method: String,
    path: String,
    key: String,
    models: Vec<String>,
}
struct Row {
    version: Version,
    id: String,
    service: String,
    case: Option<String>,
    summary: Option<Summary>,
}

impl Row {
    fn parse(
        doc: &Document,
        root: &Path,
        source: &Source,
        scope: Option<&str>,
    ) -> Result<(Self, Vec<u8>)> {
        let item = doc.read()?;
        let mut bytes = Vec::new();
        let summary = if !item.deleted
            && item.kind == "Operation"
            && scope.is_none_or(|id| id == item.service)
        {
            let markdown = source.docs.get(&item.id).cloned();
            let data = if let Some(version) = &markdown {
                let text =
                    document_source::read_doc(root, &item.id)?.ok_or("读取时文件已变化，请重试")?;
                if document_source::doc_version(root, &item.id)?.as_ref() != Some(version) {
                    return Err("读取时文件已变化，请重试".into());
                }
                let blocks = api_docs::parse(&text, &item, &source.models)
                    .map_err(|e| format!("{} · {e}", item.name))?;
                json!({"blocks":blocks})
            } else {
                detail(&item, &source.models)
            };
            bytes = serde_json::to_vec(&data).map_err(err)?;
            let key = hash(&bytes);
            Some(Summary {
                markdown,
                name: item.name,
                folder: item.folder,
                path: public_path(&item.request).to_owned(),
                method: item.request.method,
                key,
                models: item
                    .responses
                    .iter()
                    .filter_map(|r| r["modelRef"].as_str().map(str::to_owned))
                    .collect(),
            })
        } else {
            None
        };
        let row = Row {
            version: doc.version.clone(),
            id: item.id,
            service: item.service,
            case: (item.kind == "Case").then_some(if item.snapshot {
                String::new()
            } else {
                item.operation_ref
            }),
            summary,
        };
        Ok((row, bytes))
    }
}

#[derive(Clone, Copy)]
struct Asset {
    offset: u64,
    len: usize,
    gzip: usize,
}
#[derive(Default)]
struct Pack {
    assets: HashMap<String, Asset>,
    end: u64,
}
impl Pack {
    // 只复制仍有引用的片段，反复编辑不会让旧详情无限累积。
    fn reuse(
        &mut self,
        out: &mut impl Write,
        key: &str,
        previous: Option<&Arc<Site>>,
    ) -> Result<()> {
        if !self.assets.contains_key(key) {
            let old = previous.ok_or("缺少文档快照")?;
            let asset = *old.pack.assets.get(key).ok_or("缺少页面缓存")?;
            let bytes = asset.len + asset.gzip;
            old.copy(asset.offset, bytes, out).map_err(err)?;
            self.assets.insert(
                key.to_owned(),
                Asset {
                    offset: self.end,
                    ..asset
                },
            );
            self.end += bytes as u64;
        }
        Ok(())
    }

    fn append(&mut self, out: &mut impl Write, key: &str, body: &[u8]) -> Result<()> {
        if self.assets.contains_key(key) {
            return Ok(());
        }
        let mut compressed = Vec::new();
        if body.len() >= 1024 {
            let mut gzip = GzEncoder::new(&mut compressed, Compression::fast());
            gzip.write_all(body).map_err(err)?;
            gzip.finish().map_err(err)?;
            if compressed.len() >= body.len() {
                compressed.clear()
            }
        }
        let asset = Asset {
            offset: self.end,
            len: body.len(),
            gzip: compressed.len(),
        };
        out.write_all(body)
            .and_then(|_| out.write_all(&compressed))
            .map_err(err)?;
        self.end += (asset.len + asset.gzip) as u64;
        self.assets.insert(key.to_owned(), asset);
        Ok(())
    }
}

pub(super) struct Site {
    book: Option<wingapi_app::docs::book::Cache>,
    files: HashMap<PathBuf, Arc<Row>>,
    project: String,
    scope: Option<String>,
    english: bool,
    collections: BTreeMap<String, String>,
    models: HashMap<String, String>,
    pub(super) keys: Vec<String>,
    page: String,
    pack: Pack,
    file: Mutex<File>,
    pub count: usize,
}

impl Site {
    pub(super) fn build_book(
        ws: &Workspace,
        tree: &Outline,
        previous: Option<&Arc<Self>>,
    ) -> Result<(Arc<Self>, usize)> {
        let mut output = BufWriter::with_capacity(65536, tempfile::tempfile().map_err(err)?);
        let mut pack = Pack::default();
        let result = wingapi_app::docs::book::compile(
            ws,
            tree,
            previous.and_then(|p| p.book.as_ref()),
            |key, body| {
                if let Some(bytes) = body {
                    pack.append(&mut output, key, bytes)
                } else {
                    pack.reuse(&mut output, key, previous)
                }
            },
        )?;
        let page = hash(result.html.as_bytes());
        pack.append(&mut output, &page, result.html.as_bytes())?;
        let file = Mutex::new(output.into_inner().map_err(err)?);
        Ok((
            Arc::new(Self {
                book: Some(result.cache),
                files: HashMap::new(),
                project: tree.title.clone(),
                scope: None,
                english: english(),
                collections: BTreeMap::new(),
                models: HashMap::new(),
                count: result.keys.len(),
                keys: result.keys,
                page,
                pack,
                file,
            }),
            result.parsed,
        ))
    }
    // 同一扩展会话内复用未变文件。模型变更只使引用该模型的接口失效。
    pub fn build(
        root: &Path,
        scope: Option<&str>,
        previous: Option<&Arc<Self>>,
    ) -> Result<(Arc<Self>, usize)> {
        let source = Source::open(root)?;
        if let Some(id) = scope
            && !source.collections.contains_key(id)
        {
            return Err(translated!("找不到集合 {id}", "Collection not found: {id}"));
        }
        let previous = previous.filter(|s| s.scope.as_deref() == scope);

        let models: HashMap<_, _> = source
            .models
            .iter()
            .map(|(id, s)| (id.clone(), hash(&serde_json::to_vec(s).unwrap())))
            .collect();
        let mut changed = Vec::new();
        let mut current = Vec::with_capacity(source.files.len());
        for doc in &source.files {
            let cached = previous.and_then(|old| {
                let row = old.files.get(&doc.path)?;
                if doc.version != row.version
                    || row
                        .summary
                        .as_ref()
                        .is_some_and(|s| s.markdown.as_ref() != source.docs.get(&row.id))
                {
                    return None;
                }
                if let Some(info) = &row.summary
                    && info
                        .models
                        .iter()
                        .any(|k| old.models.get(k) != models.get(k))
                {
                    return None;
                }
                Some(row.clone())
            });
            if cached.is_none() {
                changed.push(current.len());
            }
            current.push(cached);
        }
        let parsed = changed.len();
        if parsed == 0
            && let Some(old) = previous
            && old.files.len() == current.len()
            && old.english == english()
            && old.project == source.name
            && old.collections == source.collections
        {
            source.check()?;
            return Ok((old.clone(), 0));
        }
        let mut pack = Pack::default();
        let mut output = BufWriter::with_capacity(65536, tempfile::tempfile().map_err(err)?);
        let read = |i: usize| Row::parse(&source.files[i], root, &source, scope);
        let mut save = |i: usize, (row, bytes): (Row, Vec<u8>)| -> Result<()> {
            if let Some(info) = &row.summary {
                pack.append(&mut output, &info.key, &bytes)?;
            }
            current[i] = Some(Arc::new(row));
            Ok(())
        };
        // 大批量更新时最多三个线程读文件，主生成线程负责压缩。限制排队数量，避免积压详情。
        let workers = if parsed >= 256 {
            std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).min(3))
        } else {
            1
        };
        if workers < 2 {
            for i in changed {
                save(i, read(i)?)?;
            }
        } else {
            std::thread::scope(|scope| -> Result<()> {
                let (tx, rx) = std::sync::mpsc::sync_channel(2);
                for chunk in changed.chunks(parsed.div_ceil(workers)) {
                    let tx = tx.clone();
                    scope.spawn(move || {
                        for &i in chunk {
                            if tx.send((i, read(i))).is_err() {
                                break;
                            }
                        }
                    });
                }
                drop(tx);
                for (i, result) in rx {
                    save(i, result?)?;
                }
                Ok(())
            })?;
        }
        source.check()?;
        let project = source.name;
        let collections = source.collections;
        let mut files = HashMap::with_capacity(current.len());
        for (doc, row) in source.files.into_iter().zip(&current) {
            files.insert(doc.path, row.clone().ok_or("接口解析中断")?);
        }
        drop(source.models);
        let mut ids = HashMap::with_capacity(current.len());
        for row in current.iter().flatten() {
            if ids.insert(&row.id, row.case.is_none()).is_some() {
                return Err(translated!("重复 ID {}", "Duplicate ID {}", row.id));
            }
        }
        let mut keys = Vec::new();
        let mut positions = HashMap::new();
        let mut entries = Vec::new();
        for row in current.iter().flatten() {
            if let Some(parent) = &row.case
                && !parent.is_empty()
            {
                if ids.get(parent) != Some(&true) {
                    return Err(translated!(
                        "用例引用不存在 {parent}",
                        "Missing request for case: {parent}"
                    ));
                }
                if row.service.is_empty() {
                    continue;
                }
            }
            if scope.is_some_and(|id| id != row.service) {
                continue;
            }
            let collection = collections.get(&row.service).ok_or_else(|| {
                translated!("找不到集合 {}", "Collection not found: {}", row.service)
            })?;
            let collection = if collection == "我的接口" {
                tr("我的接口")
            } else {
                collection
            };
            let Some(info) = &row.summary else { continue };
            let key = &info.key;
            let n = *positions.entry(key).or_insert_with(|| {
                keys.push(key.clone());
                keys.len() - 1
            });
            pack.reuse(&mut output, key, previous)?;
            entries.push((
                &row.id,
                &info.name,
                &info.method,
                &info.path,
                collection,
                &info.folder,
                n,
            ));
        }
        let count = entries.len();
        drop(ids);
        drop(positions);
        let title = if project == "本地工作区" {
            tr("本地工作区")
        } else {
            &project
        };
        let mut catalog = serde_json::to_string(&(title, &entries, &keys)).map_err(err)?;
        drop(entries);
        drop(current);
        if catalog.contains('<') {
            catalog = catalog.replace('<', "\\u003c");
        }
        // 仅翻译模板里的固定文案，最后再插入项目数据。
        let mut template = String::new();
        let mut rest = include_str!("../docs.html");
        while let Some((head, tail)) = rest.split_once("{{") {
            let (label, tail) = tail.split_once("}}").ok_or("文档模板缺失")?;
            template.push_str(head);
            template.push_str(tr(label));
            rest = tail;
        }
        template.push_str(rest);
        let html = template
            .replace("__WINGAPI_LANG__", if english() { "en" } else { "zh-CN" })
            .replace("__WINGAPI_DATA__", &catalog);
        drop(catalog);
        let page = hash(html.as_bytes());
        pack.append(&mut output, &page, html.as_bytes())?;
        let file = Mutex::new(output.into_inner().map_err(err)?);
        Ok((
            Arc::new(Self {
                book: None,
                files,
                project,
                scope: scope.map(str::to_owned),
                english: english(),
                collections,
                models,
                keys,
                page,
                pack,
                file,
                count,
            }),
            parsed,
        ))
    }

    fn copy(&self, offset: u64, len: usize, out: &mut impl Write) -> io::Result<()> {
        let mut file = self
            .file
            .lock()
            .map_err(|_| io::Error::other(tr("文档缓存不可用")))?;
        file.seek(SeekFrom::Start(offset))?;
        let n = io::copy(&mut (&mut *file).take(len as u64), out)?;
        if n != len as u64 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        Ok(())
    }

    pub fn lookup(&self, path: &str, gzip: bool) -> Option<(&str, u64, usize, bool)> {
        let key = match path {
            "" | "index.html" => &self.page,
            _ => {
                let key = path.strip_prefix("details/")?.strip_suffix(".json")?;
                if key == self.page {
                    return None;
                }
                self.pack.assets.get_key_value(key)?.0
            }
        };
        let asset = self.pack.assets[key];
        if gzip && asset.gzip != 0 {
            Some((key, asset.offset + asset.len as u64, asset.gzip, true))
        } else {
            Some((key, asset.offset, asset.len, false))
        }
    }

    pub fn read(&self, offset: u64, len: usize) -> io::Result<Vec<u8>> {
        let mut buf = Vec::with_capacity(len);
        self.copy(offset, len, &mut buf)?;
        Ok(buf)
    }

    pub fn export_html(&self, path: &Path) -> Result<()> {
        let parent = path.parent().ok_or("缺少目录")?;
        let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(err)?;
        {
            let mut output = BufWriter::new(&mut tmp);
            let page = self.pack.assets[&self.page];
            let html = self.read(page.offset, page.len).map_err(err)?;
            let html = std::str::from_utf8(&html).map_err(err)?;
            let (head, tail) = html
                .split_once("<!--WINGAPI_DETAILS-->")
                .ok_or("文档模板缺失")?;
            output.write_all(head.as_bytes()).map_err(err)?;
            for (i, key) in self.keys.iter().enumerate() {
                let asset = self.pack.assets[key];
                let bytes = self.read(asset.offset, asset.len).map_err(err)?;
                let data = std::str::from_utf8(&bytes)
                    .map_err(err)?
                    .replace('<', "\\u003c");
                write!(
                    output,
                    r#"<script type="application/json" id="d{i}">{data}</script>"#
                )
                .map_err(err)?;
            }
            output.write_all(tail.as_bytes()).map_err(err)?;
            output.flush().map_err(err)?;
        }
        tmp.as_file().sync_data().map_err(err)?;
        if self.book.is_some() {
            tmp.persist_noclobber(path).map_err(err)?;
        } else {
            tmp.persist(path).map_err(err)?;
        }
        Ok(())
    }

    pub fn export_site(&self, parent: &Path) -> Result<PathBuf> {
        let dir = tempfile::Builder::new()
            .prefix("wingapi-docs-")
            .tempdir_in(parent)
            .map_err(err)?;
        fs::create_dir(dir.path().join("details")).map_err(err)?;
        for key in self.keys.iter().chain([&self.page]) {
            let path = if key == &self.page {
                "index.html".to_owned()
            } else {
                format!("details/{key}.json")
            };
            let asset = self.pack.assets[key];
            let mut file = File::create(dir.path().join(&path)).map_err(err)?;
            self.copy(asset.offset, asset.len, &mut file).map_err(err)?;
            if asset.gzip != 0 {
                let mut gz = File::create(dir.path().join(format!("{path}.gz"))).map_err(err)?;
                self.copy(asset.offset + asset.len as u64, asset.gzip, &mut gz)
                    .map_err(err)?;
            }
        }
        Ok(dir.keep())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docs_book_reuses_only_unchanged_public_pages() {
        use wingapi_app::docs::book::{Entry, Page};
        let temp = project();
        let root = temp.path();
        save(root, 2, "Public API");
        save(root, 3, "Private API");
        let ws = Workspace::open(root).unwrap();
        let mut tree = Outline::load(&ws, "main").unwrap();
        tree.entries.push(Entry::api(ws.find("item_2").unwrap()));
        tree.save(&ws).unwrap();
        let intro = Page::load(&ws, &tree.entries[0], false).unwrap();
        intro.store(&ws, "# 指南\n<Api ref=\"item_2\" />").unwrap();
        let (first, n) = Site::build_book(&ws, &tree, None).unwrap();
        assert_eq!(n, 2);
        let (warm, n) = Site::build_book(&ws, &tree, Some(&first)).unwrap();
        assert_eq!(n, 0);
        let en = Page::load(&ws, &tree.entries[0], true).unwrap();
        en.store(&ws, "# New guide").unwrap();
        let (next, n) = Site::build_book(&ws, &tree, Some(&warm)).unwrap();
        assert_eq!(n, 1);
        let dir = next.export_site(root).unwrap();
        let html = fs::read_to_string(dir.join("index.html")).unwrap();
        assert!(!html.contains("New guide"));
        let details =
            fs::read_to_string(dir.join(format!("details/{}.json", next.keys[0]))).unwrap();
        assert!(details.contains("New guide"));
        let offline = root.join("offline.html");
        next.export_html(&offline).unwrap();
        let html = fs::read_to_string(&offline).unwrap();
        assert!(
            html.contains("Public API")
                && html.contains("New guide")
                && !html.contains("Private API")
        );
        assert!(!html.contains("<!--WINGAPI_DETAILS-->"));
        tree.entries.pop();
        tree.save(&ws).unwrap();
        assert!(Site::build_book(&ws, &tree, Some(&next)).is_err());
    }

    #[test]
    fn site_excludes_samples_and_values() {
        let mut d = Item::new("例子", "GET", "https://user:secret@host/me?token=secret");
        d.request
            .headers
            .push(Field::new("Authorization", "secret"));
        d.request.body = "secret".into();
        d.request_schema = json!({"properties":{"id":{"type":"integer","example":"secret"}}});
        assert_eq!(public_path(&d.request), "/me");
        let info = detail(&d, &BTreeMap::new()).to_string();
        assert!(!info.contains("secret"));
        assert!(info.contains("integer"));
    }

    fn project() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("wingapi.yaml"),
            include_str!("../../../../../fixtures/v1/wingapi.yaml"),
        )
        .unwrap();
        fs::create_dir(root.path().join("services")).unwrap();
        fs::create_dir(root.path().join("models")).unwrap();
        root
    }
    fn save(root: &Path, index: usize, desc: &str) {
        let mut item = Item::new(&format!("接口{index}"), "GET", &format!("/items/{index}"));
        item.id = format!("item_{index}");
        item.service = "library".into();
        item.description = desc.into();
        if index == 1 {
            item.responses
                .push(json!({"modelRef":"result","status":200}));
        }
        fs::write(
            root.join(format!("services/{index}.yaml")),
            serde_json::to_vec(&item).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn collection_docs_isolate_details_and_refresh_language() {
        let temp = project();
        let root = temp.path();
        let manifest = root.join("wingapi.yaml");
        let mut yaml = fs::read_to_string(&manifest).unwrap();
        yaml.push_str("\n  - id: other\n    protocol: http\n    name: 其他集合\n");
        fs::write(manifest, yaml).unwrap();
        save(root, 0, "保留 {{名称}}");
        let mut other = Item::new("其他接口", "GET", "/other");
        other.service = "other".into();
        other.description = "其他详情".into();
        fs::write(
            root.join("services/other.yaml"),
            serde_json::to_vec(&other).unwrap(),
        )
        .unwrap();

        let (all, _) = Site::build(root, None, None).unwrap();
        assert_eq!(all.count, 2);
        let (one, _) = Site::build(root, Some("library"), Some(&all)).unwrap();
        assert_eq!((one.count, one.keys.len()), (1, 1));
        let excluded = all.keys.iter().find(|k| !one.keys.contains(k)).unwrap();
        let path = format!("details/{excluded}.json");
        assert!(one.lookup(&path, false).is_none());
        let dir = one.export_site(root).unwrap();
        assert!(!dir.join(path).exists());
        let zh = fs::read_to_string(dir.join("index.html")).unwrap();
        assert!(zh.contains("请求参数") && !zh.contains("其他接口"));

        crate::language::Language::English.activate();
        let (en, parsed) = Site::build(root, Some("library"), Some(&one)).unwrap();
        assert_eq!(parsed, 0);
        let html = root.join("one.html");
        en.export_html(&html).unwrap();
        let text = fs::read_to_string(html).unwrap();
        assert!(text.contains(r#"lang="en""#) && text.contains("Request parameters"));
        assert!(text.contains("保留 {{名称}}") && !text.contains("请求参数"));
        assert!(!text.contains("其他详情") && !text.contains("其他集合"));
        assert!(Site::build(root, Some("missing"), Some(&en)).is_err());
        assert_eq!(Site::build(root, None, Some(&en)).unwrap().0.count, 2);
    }

    #[test]
    fn large_catalog_is_stable_across_rebuilds() {
        let temp = project();
        let root = temp.path();
        for i in 0..300 {
            save(root, i, &format!("说明{i}"));
        }
        let (first, _) = Site::build(root, None, None).unwrap();
        let (second, _) = Site::build(root, None, None).unwrap();
        assert_eq!(first.page, second.page);
        assert_eq!(first.keys.len(), 300);
        fs::write(root.join("services/0.yaml"), "invalid").unwrap();
        assert!(Site::build(root, None, None).is_err());
        save(root, 0, "说明0");
        let (next, parsed) = Site::build(root, None, Some(&first)).unwrap();
        assert_eq!(parsed, 1);
        assert_eq!(next.page, first.page);
    }

    #[test]
    fn authored_docs_refresh_and_fall_back() {
        let temp = project();
        let root = temp.path();
        save(root, 1, "fallback-description");
        fs::write(root.join("models/result.json"),r#"{"kind":"Model","id":"result","format":1,"schema":{"properties":{"starId":{"type":"integer"}}}}"#).unwrap();
        let path = root.join("docs/api/item_1.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let (mut site, _) = Site::build(root, None, None).unwrap();
        for (content, expected, absent) in [
            (
                Some("# custom-heading\n</script><script>bad()\n<Responses />"),
                "custom-heading",
                "fallback-description",
            ),
            (Some("# revised"), "revised", "custom-heading"),
            (None, "fallback-description", "revised"),
        ] {
            if let Some(text) = content {
                fs::write(&path, text).unwrap()
            } else {
                fs::remove_file(&path).unwrap()
            }
            let (next, n) = Site::build(root, None, Some(&site)).unwrap();
            assert_eq!(n, 1);
            let file = root.join("output.html");
            next.export_html(&file).unwrap();
            let html = fs::read_to_string(file).unwrap();
            assert!(html.contains(expected) && !html.contains(absent));
            assert!(!html.contains("</script><script>bad()"));
            if expected == "custom-heading" {
                assert!(html.contains("starId"))
            }
            site = next;
        }
    }

    #[test]
    fn incremental_and_dedup() {
        let temp = project();
        let root = temp.path();
        for n in 0..4 {
            save(root, n, "example")
        }
        let (first, n) = Site::build(root, None, None).unwrap();
        assert_eq!((n, first.count, first.keys.len()), (4, 4, 2));
        let (same, n) = Site::build(root, None, Some(&first)).unwrap();
        assert!(Arc::ptr_eq(&first, &same) && n == 0);
        save(root, 3, "modified");
        let (second, n) = Site::build(root, None, Some(&first)).unwrap();
        assert_eq!((n, second.keys.len()), (1, 3));
        fs::write(
            root.join("models/result.json"),
            r#"{"kind":"Model","id":"result","format":1,"schema":{"type":"boolean"}}"#,
        )
        .unwrap();
        fs::remove_file(root.join("services/2.yaml")).unwrap();
        let (third, n) = Site::build(root, None, Some(&second)).unwrap();
        assert_eq!((n, third.count), (1, 3));
        let html = root.join("output.html");
        third.export_html(&html).unwrap();
        let s = fs::read_to_string(html).unwrap();
        assert!(s.contains("boolean") && s.contains("modified") && !s.contains("item_2"));
        let manifest = root.join("wingapi.yaml");
        fs::write(
            &manifest,
            fs::read_to_string(&manifest)
                .unwrap()
                .replace("图书服务", "新项目"),
        )
        .unwrap();
        let (renamed, n) = Site::build(root, None, Some(&third)).unwrap();
        assert!(n == 0 && renamed.project == "新项目");
    }

    #[test]
    fn static_and_offline_outputs_are_consistent() {
        let temp = project();
        let root = temp.path();
        save(root, 0, &"</script><script>bad".repeat(150));
        let (site, _) = Site::build(root, None, None).unwrap();
        let dest = site.export_site(root).unwrap();
        let page = fs::read_to_string(dest.join("index.html")).unwrap();
        assert!(!page.contains("script>bad") && page.contains("接口0"));
        let file = format!("details/{}.json", site.keys[0]);
        let data = fs::read_to_string(dest.join(&file)).unwrap();
        assert!(data.contains("</script><script>bad"));
        for name in ["index.html", &file] {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(File::open(dest.join(format!("{name}.gz"))).unwrap())
                .read_to_end(&mut out)
                .unwrap();
            assert_eq!(out, fs::read(dest.join(name)).unwrap());
        }
        let single = root.join("offline.html");
        site.export_html(&single).unwrap();
        let s = fs::read_to_string(single).unwrap();
        assert!(!s.contains("</script><script>bad"));
        assert!(s.contains("id=\"d0\"") && s.contains("\\u003c/script>"));
        assert!(site.lookup("../wingapi.yaml", false).is_none());
        assert!(site.lookup("details/unknown.json", false).is_none());
    }
}
