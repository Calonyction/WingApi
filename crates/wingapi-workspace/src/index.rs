//! 本机可重建的搜索摘要。索引从不作为发送或写回时的请求来源。
use super::*;
use serde::Deserialize;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(super) struct Stamp {
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    unix: (u64, u64, i64, i64),
}
pub(super) fn stamp(path: &Path) -> Result<Stamp> {
    let m = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !m.is_file() || m.len() > 32 * 1024 * 1024 {
        return Err(format!("项目文件无效 {}", path.display()));
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(Stamp {
        len: m.len(),
        modified: m.modified().map_err(|e| e.to_string())?,
        #[cfg(unix)]
        unix: (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()),
    })
}

pub(super) type Cache = BTreeMap<PathBuf, (Stamp, Item)>;
pub(super) fn key(root: &Path) -> String {
    let mut h = DefaultHasher::new();
    root.hash(&mut h);
    format!("{:016x}", h.finish())
}
// 大目录按路径稳定分片，单文件变动只重写所在分片。小目录沿用原索引格式。
pub(super) fn parts(len: usize) -> usize {
    if len > 512 { 64 } else { 1 }
}

pub(super) fn part(file: &Path, count: usize) -> usize {
    if count == 1 {
        return 0;
    }
    let mut h = DefaultHasher::new();
    file.hash(&mut h);
    h.finish() as usize % count
}

fn path(dir: &Path, root: &Path, n: usize, count: usize) -> PathBuf {
    let key = key(root);
    if count == 1 {
        dir.join(format!("catalog-v1-{key}.json"))
    } else {
        dir.join(format!("catalog-v1-{key}-{n}.json"))
    }
}
pub(super) fn read(dir: &Path, root: &Path, n: usize, count: usize) -> Cache {
    let file = path(dir, root, n, count);
    let Ok(meta) = fs::symlink_metadata(&file) else {
        return Cache::new();
    };
    if !meta.is_file() {
        return Cache::new();
    }
    // 极长描述仍可能使单个分片超过普通项目文件的上限。只对本机缓存流式解析。
    if meta.len() > 32 * 1024 * 1024 {
        return File::open(file)
            .ok()
            .and_then(|f| serde_json::from_reader(std::io::BufReader::new(f)).ok())
            .unwrap_or_default();
    }
    fs::read(file)
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default()
}
fn summary(it: &Item) -> Item {
    let mut d = Item::new(&it.name, &it.request.method, &it.request.path);
    d.request = d.request.sanitized();
    d.postman_id.clone_from(&it.postman_id);
    d.postman_order = it.postman_order;
    d.kind = it.kind.clone();
    d.id = it.id.clone();
    d.service = it.service.clone();
    d.folder = it.folder.clone();
    d.description = it.description.clone();
    d.owner = it.owner.clone();
    d.status = it.status.clone();
    d.tags = it.tags.clone();
    d.deleted = it.deleted;
    d.operation_ref = it.operation_ref.clone();
    d.snapshot = it.snapshot;
    d
}
impl Workspace {
    pub fn local_key(&self) -> String {
        format!("{}-{}", self.manifest.id, key(&self.root))
    }
    pub fn write_index(&self, dir: &Path) -> Result<()> {
        self.write_parts(dir, &vec![true; parts(self.items.len())])
    }
    pub(super) fn write_parts(&self, dir: &Path, dirty: &[bool]) -> Result<()> {
        let mut groups = vec![Vec::new(); dirty.len()];
        for item in &self.items {
            let (file, _) = &self.saved[&item.id];
            let n = part(file, dirty.len());
            if dirty[n]
                && let Some(version) = self.versions.get(&item.id)
            {
                groups[n].push((file, version, item));
            }
        }
        for (n, group) in groups.into_iter().enumerate() {
            if !dirty[n] {
                continue;
            }
            // 每次只构建一个分片，避免把整个项目及其 JSON 同时保留在内存。
            let map: BTreeMap<_, _> = group
                .into_iter()
                .map(|(file, version, item)| (file, (version, summary(item))))
                .collect();
            let data = serde_json::to_string(&map).map_err(|e| e.to_string())?;
            atomic_inner(&path(dir, &self.root, n, dirty.len()), &data, false)?;
        }
        Ok(())
    }
    pub fn read_item(&self, key: &str) -> Result<Item> {
        self.read_entry(self.find(key)?).map(std::borrow::Cow::into_owned)
    }
    /// 批量遍历目录时按位置读取，避免逐条查找 ID 和复制已加载的正文。
    pub fn read_item_at(&self, index: usize) -> Result<std::borrow::Cow<'_, Item>> {
        self.read_entry(self.items.get(index).ok_or("请求不在项目中")?)
    }
    fn read_entry<'a>(&'a self, item: &'a Item) -> Result<std::borrow::Cow<'a, Item>> {
        let (file, raw) = self.saved.get(&item.id).ok_or("请求不在项目中")?;
        if !raw.is_empty() {
            return Ok(std::borrow::Cow::Borrowed(item));
        }
        let mut d: Item = decode(file, &self.lazy_text(&item.id, file)?)?;
        if d.id != item.id
            || d.format != 1
            || d.kind != item.kind
            || (!d.service.is_empty() && d.service != item.service)
        {
            return Err("索引与文件不一致，请重新加载项目".into());
        }
        if d.service.is_empty() {
            d.service = item.service.clone()
        }
        if d.name.is_empty() {
            d.name = d.id.clone()
        }
        Ok(std::borrow::Cow::Owned(d))
    }
    pub fn resolve_saved(&self, key: &str) -> Result<Item> {
        self.resolve(&self.read_item(key)?)
    }
    pub(super) fn lazy_text(&self, key: &str, path: &Path) -> Result<String> {
        let data = read_text(path)?;
        if self.versions.get(key) != Some(&stamp(path)?) {
            return Err(format!("外部修改冲突，请重新加载 {}", path.display()));
        }
        Ok(data)
    }
    /// 只比较单个已知文件的元数据。未保存的本地草稿没有对应文件。
    pub fn file_changed(&self, key: &str) -> bool {
        self.saved
            .get(key)
            .is_some_and(|(path, _)| stamp(path).ok().as_ref() != self.versions.get(key))
    }
    pub fn version_matches(&self, other: &Self, key: &str) -> bool {
        self.versions.get(key) == other.versions.get(key)
    }
    pub fn same_files(&self, other: &Self) -> bool {
        self.versions == other.versions && self.head == other.head
    }
}
