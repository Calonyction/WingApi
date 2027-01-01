//! 文档生成只保留目录、文件版本与模型。每次解析一个文件，避免复制整个工作区。
use super::*;

#[derive(Clone, PartialEq)]
pub struct Version(Stamp);

pub struct Source {
    pub name: String,
    pub collections: BTreeMap<String, String>,
    pub models: BTreeMap<String, serde_json::Value>,
    pub files: Vec<Document>,
    pub docs: BTreeMap<String, Version>,
    manifest: PathBuf,
    version: Stamp,
}

pub struct Document {
    pub path: PathBuf,
    pub version: Version,
}

impl Workspace {
    // 站点按大纲读取指定接口，不需要遍历或反序列化其他集合。
    pub fn document_request(&self, id: &str) -> Result<Document> {
        let (path, _) = self.saved.get(id).ok_or("请求不在项目中")?;
        if path
            .ancestors()
            .take_while(|p| *p != self.root)
            .any(Path::is_symlink)
        {
            return Err("文档路径不支持符号链接".into());
        }
        Ok(Document {
            path: path.clone(),
            version: Version(stamp(path)?),
        })
    }

    // 运行集合时按版本读取索引中没有的正文，已加载的请求继续共享原快照。
    pub fn deferred_request(&self, id: &str) -> Result<Option<Document>> {
        let (path, raw) = self.saved.get(id).ok_or("请求不在项目中")?;
        if !raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(Document {
            path: path.clone(),
            version: Version(self.versions.get(id).ok_or("请求版本不存在")?.clone()),
        }))
    }
}

impl Source {
    pub fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize().map_err(|e| e.to_string())?;
        let _lock = transaction::project_lock(&root, true, 500)?;
        let manifest = root.join("wingapi.yaml");
        let version = stamp(&manifest)?;
        let m: Manifest = decode(&manifest, &read_text(&manifest)?)?;
        validate(&m)?;
        let collections = m
            .services
            .into_iter()
            .map(|c| {
                let name = if c.name.is_empty() {
                    c.id.clone()
                } else {
                    c.name
                };
                (c.id, name)
            })
            .collect();
        let mut files = vec![];
        for dir in ["services", "cases"] {
            collect(&root.join(dir), &mut files, 0)?
        }
        files.sort();
        // 只在采集快照时持有共享锁，解析接口和压缩文档时允许工作区保存。
        let files = files
            .into_iter()
            .map(|path| {
                let version = Version(stamp(&path)?);
                Ok(Document { path, version })
            })
            .collect::<Result<_>>()?;
        let models = Workspace::model_files_at(&root)?
            .into_iter()
            .map(|(id, (_, mut doc))| (id, doc["schema"].take()))
            .collect();
        let mut docs = BTreeMap::new();
        let dir = root.join("docs/api");
        if root.join("docs").is_symlink() || dir.is_symlink() {
            return Err("文档路径不支持符号链接".into());
        }
        if dir.try_exists().map_err(|e| e.to_string())? {
            for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                if let Some(name) = entry
                    .file_name()
                    .to_str()
                    .and_then(|n| n.strip_suffix(".md"))
                    && safe_id(name).is_ok()
                    && let Some(version) = doc_version(&root, name)?
                {
                    docs.insert(name.into(), version);
                }
            }
        }
        Ok(Self {
            docs,
            name: m.name,
            collections,
            models,
            files,
            manifest,
            version,
        })
    }
    pub fn check(&self) -> Result<()> {
        if stamp(&self.manifest)? != self.version {
            return Err("项目配置已变化，请重新生成文档".into());
        }
        Ok(())
    }
}

impl Document {
    pub fn read(&self) -> Result<Item> {
        let mut d: Item = decode(&self.path, &read_text(&self.path)?)?;
        if self.version.0 != stamp(&self.path)? {
            return Err("读取时文件已变化，请重试".into());
        }
        if d.format != 1 || !matches!(d.kind.as_str(), "Operation" | "Case") {
            return Err(format!("不支持的资源 {}", self.path.display()));
        }
        safe_id(&d.id)?;
        if d.kind == "Case" && !d.snapshot && d.operation_ref.is_empty() {
            return Err(format!("用例缺少接口引用 {}", d.id));
        }
        if d.name.is_empty() {
            d.name = d.id.clone()
        }
        Ok(d)
    }
}

// 用稳定的接口 ID 关联文档，重命名和移动目录不改变文件路径。
fn doc_path(root: &Path, id: &str) -> Result<PathBuf> {
    managed_path(root, &format!("docs/api/{id}.md"))
}

pub fn doc_version(root: &Path, id: &str) -> Result<Option<Version>> {
    file_version(root, &format!("docs/api/{id}.md"))
}

pub fn file_version(root: &Path, file: &str) -> Result<Option<Version>> {
    let path = managed_path(root, file)?;
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let version = stamp(&path)?;
    if fs::metadata(&path).map_err(|e| e.to_string())?.len() > 2 * 1024 * 1024 {
        return Err("文档超过 2 MiB".into());
    }
    Ok(Some(Version(version)))
}

pub fn read_doc(root: &Path, id: &str) -> Result<Option<String>> {
    if doc_version(root, id)?.is_none() {
        return Ok(None);
    }
    read_text(&doc_path(root, id)?).map(Some)
}

impl Workspace {
    pub fn doc_models(&self, item: &Item) -> Result<BTreeMap<String, serde_json::Value>> {
        let ids: std::collections::BTreeSet<_> = item
            .responses
            .iter()
            .filter_map(|r| r["modelRef"].as_str())
            .collect();
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let mut models = self.models()?;
        models.retain(|id, _| ids.contains(id.as_str()));
        Ok(models)
    }

    pub fn save_doc(&self, id: &str, expected: Option<&str>, markdown: &str) -> Result<()> {
        self.save_document(&format!("docs/api/{id}.md"), expected, markdown, None)
    }
}

fn managed_path(root: &Path, file: &str) -> Result<PathBuf> {
    if !api_docs::managed(file) {
        return Err("无效的文档路径".into());
    }
    let path = root.join(file);
    if path
        .ancestors()
        .take_while(|p| *p != root)
        .any(Path::is_symlink)
    {
        return Err("文档路径不支持符号链接".into());
    }
    Ok(path)
}
pub fn read_file(root: &Path, file: &str) -> Result<Option<String>> {
    let path = managed_path(root, file)?;
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    if fs::symlink_metadata(&path)
        .map_err(|e| e.to_string())?
        .len()
        > 2 * 1024 * 1024
    {
        return Err("文档超过 2 MiB".into());
    }
    read_text(&path).map(Some)
}
impl Workspace {
    pub fn save_document(
        &self,
        file: &str,
        expected: Option<&str>,
        text: &str,
        original: Option<(&str, Option<&str>)>,
    ) -> Result<()> {
        let _lock = self.lock_writes(500)?;
        self.current("")?;
        if let Some((_, id)) = file.split_once("/api/") {
            let id = id.trim_end_matches(".md");
            self.current(id)?;
            let d = self.find(id)?;
            if d.id != id || d.kind != "Operation" || d.deleted || self.item_path(id).is_none() {
                return Err("请先保存接口".into());
            }
        }
        if text.len() > 2 * 1024 * 1024 {
            return Err("文档超过 2 MiB".into());
        }
        if read_file(&self.root, file)?.as_deref() != expected
            || (if let Some((zh, base)) = original {
                read_file(&self.root, zh)?.as_deref() != base
            } else {
                false
            })
        {
            return Err("文档已被修改，请重新读取后合并".into());
        }
        atomic(&managed_path(&self.root, file)?, text)
    }
}
