//! 目录结构随项目版本重建，筛选结果随视图重建。动画帧只绘制可见行。
use super::{Item, State, Workspace};
use std::cmp::Ordering as Order;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

// 按连续数字的有效位数和值排序，避免长编号溢出。数值相同的短编号在前。
fn natural_cmp(mut a: &str, mut b: &str) -> Order {
    fn digits(s: &str) -> (&str, &str) {
        s.split_at(s.bytes().take_while(u8::is_ascii_digit).count())
    }
    while let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (left, rest_a) = digits(a);
            let (right, rest_b) = digits(b);
            let l = left.trim_start_matches('0');
            let r = right.trim_start_matches('0');
            let order = (l.len(), l, left.len()).cmp(&(r.len(), r, right.len()));
            if !order.is_eq() {
                return order;
            }
            (a, b) = (rest_a, rest_b);
        } else if x != y {
            return x.cmp(&y);
        } else {
            a = &a[x.len_utf8()..];
            b = &b[y.len_utf8()..];
        }
    }
    a.len().cmp(&b.len())
}

struct Search {
    cancel: Arc<AtomicBool>,
    result: mpsc::Receiver<Vec<bool>>,
}
impl Drop for Search {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Group {
    items: Vec<usize>,
    count: Option<usize>,
}

pub(super) struct Row {
    pub collection: usize,
    pub folder: Option<String>,
    pub item: Option<usize>,
    pub parent: Option<usize>,
    pub depth: usize,
    pub count: usize,
}

pub(super) fn collapse_cases(ws: &Workspace, first: usize, collapsed: &mut BTreeSet<String>) {
    let mut services = BTreeSet::new();
    for d in ws.items.iter().skip(first) {
        if !d.deleted && d.kind == "Case" && !d.operation_ref.is_empty() {
            collapsed.insert(format!("case:{}", d.operation_ref));
            if d.snapshot {
                services.insert(&d.service);
            }
        }
    }
    for c in &ws.manifest.services {
        if services.contains(&c.id) {
            collapsed.extend(c.folders.keys().map(|path| format!("{}/{path}", c.id)));
        }
    }
}

#[derive(Default)]
pub(super) struct Sidebar {
    version: u64,
    groups: Vec<Vec<(String, Group)>>,
    cases: HashMap<usize, Vec<usize>>,
    text: Vec<String>,
    large: bool,
    pending: Option<Search>,
    completed: Option<(String, Arc<Vec<bool>>)>,
    pub(super) enter_pending: bool,
    view: usize,
    query: String,
    collapsed: BTreeSet<String>,
    stars: BTreeSet<String>,
    recent: Vec<String>,
    pub(super) rows: Vec<Row>,
    pub(super) matches: Vec<usize>,
}

impl Sidebar {
    fn index(&mut self, ws: &Workspace) {
        let mut collections = HashMap::new();
        let mut groups = Vec::new();
        self.cases.clear();
        for (ci, c) in ws.manifest.services.iter().enumerate() {
            collections.insert(&c.id, ci);
            let mut folders = BTreeMap::<String, Group>::new();
            for path in c.folders.keys() {
                folders.entry(path.clone()).or_default().count = Some(0);
            }
            groups.push(folders);
        }
        let parents: HashMap<_, _> = ws
            .items
            .iter()
            .enumerate()
            .filter(|(_, d)| d.kind == "Operation" && !d.deleted)
            .map(|(i, d)| (&d.id, i))
            .collect();
        for (i, d) in ws.items.iter().enumerate() {
            let Some(&ci) = collections.get(&d.service) else {
                continue;
            };
            if d.kind == "Case"
                && !d.deleted
                && let Some(&parent) = parents.get(&d.operation_ref)
            {
                let op = &ws.items[parent];
                // 旧版先生成用例目录，再给重名接口加序号。只识别这两种自动生成的名称。
                let legacy = d.folder.strip_suffix(" · 用例").is_some_and(|path| {
                    let name = if op.folder.is_empty() {
                        Some(path)
                    } else {
                        path.strip_prefix(&op.folder).and_then(|s| s.strip_prefix('/'))
                    };
                    name.is_some_and(|name| {
                        op.name == name || op.name.strip_prefix(name)
                            .and_then(|s| s.strip_prefix(" ("))
                            .and_then(|s| s.strip_suffix(')'))
                            .is_some_and(|n| n.parse::<usize>().is_ok_and(|n| n >= 2))
                    })
                });
                if d.service == op.service && (d.folder == op.folder || legacy) {
                    self.cases.entry(parent).or_default().push(i);
                    continue;
                }
            }
            let group = groups[ci].entry(d.folder.clone()).or_default();
            group.items.push(i);
            if !d.deleted {
                *group.count.get_or_insert(0) += usize::from(d.kind == "Operation");
            }
        }
        let by_name = |&a: &usize, &b: &usize| natural_cmp(&ws.items[a].name, &ws.items[b].name);
        for cases in self.cases.values_mut() {
            cases.sort_by(by_name);
        }
        self.groups.clear();
        for mut folders in groups {
            let paths: Vec<_> = folders
                .iter()
                .filter_map(|(path, group)| group.count.map(|n| (path.clone(), n)))
                .collect();
            for (path, n) in paths {
                // 只填写了请求目录时，也要补齐没有独立配置的父目录。
                for (end, _) in path.match_indices('/').take(64) {
                    *folders
                        .entry(path[..end].into())
                        .or_default()
                        .count
                        .get_or_insert(0) += n;
                }
            }
            let mut entries: Vec<_> = folders.into_iter().collect();
            for (_, group) in &mut entries {
                group.items.sort_by(by_name);
            }
            // 分段排序，避免“书单 (2)”插入“书单”和“书单/查询”之间。
            entries.sort_by(|a, b| {
                a.0.split('/')
                    .zip(b.0.split('/'))
                    .map(|(l, r)| natural_cmp(l, r))
                    .find(|ord| !ord.is_eq())
                    .unwrap_or_else(|| a.0.len().cmp(&b.0.len()))
            });
            self.groups.push(entries);
        }
        self.large = ws.items.len() >= 4096
            || ws.items.iter().map(|i| i.description.len()).sum::<usize>() >= 512 * 1024;
        self.pending = None;
        self.completed = None;
        self.text.clear();
        self.version = ws.catalog_version();
    }

    pub(super) fn collection_has_children(&self, index: usize) -> bool {
        self.groups[index]
            .iter()
            .any(|(_, group)| group.count.is_some())
    }

    pub(super) fn searching(&self) -> bool {
        self.pending.is_some()
    }

    // 只缓存命中位图，不长期持有第二份大段描述。追加搜索词时只检查上次命中的条目。
    fn search(&mut self, ws: &Workspace, term: String) {
        let base = self
            .completed
            .as_ref()
            .filter(|(prev, _)| term.starts_with(prev))
            .map(|(_, hits)| hits.clone());
        let items = ws.items.clone();
        let (tx, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.pending = Some(Search {
            cancel: cancel.clone(),
            result,
        });
        std::thread::spawn(move || {
            let words: Vec<_> = term.split_whitespace().collect();
            let mut hits = vec![false; items.len()];
            for (i, item) in items.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                if base.as_ref().is_some_and(|old| !old[i]) {
                    continue;
                }
                hits[i] = item.matches_words(&words);
            }
            let _ = tx.send(hits);
        });
    }

    pub(super) fn update(
        &mut self,
        ws: &Workspace,
        state: &State,
        view: usize,
        query: &str,
        collapsed: &BTreeSet<String>,
    ) {
        let tree = view == 0 && query.is_empty();
        let changed =
            self.version != ws.catalog_version() || self.query != query || self.view != view;
        if changed {
            self.pending = None;
            self.enter_pending = false;
        }
        if self.version != ws.catalog_version() {
            self.index(ws);
        } else if self.pending.is_none()
            && self.view == view
            && self.query == query
            && (!tree || &self.collapsed == collapsed)
            && (view != 1 || self.stars == state.stars)
            && (view != 2 || self.recent == state.recent)
        {
            return;
        }
        self.view = view;
        self.query.clear();
        self.query.push_str(query);
        if tree {
            self.collapsed.clone_from(collapsed);
        }
        if view == 1 {
            self.stars.clone_from(&state.stars);
        }
        if view == 2 {
            self.recent.clone_from(&state.recent);
        }
        self.rows.clear();
        self.matches.clear();

        let collection_query = query.to_lowercase();
        let normalized = Item::search_query(query);
        let words: Vec<_> = normalized.split_whitespace().collect();
        if !words.is_empty() && self.large {
            if let Some(job) = &self.pending {
                match job.result.try_recv() {
                    Ok(hits) => self.completed = Some((normalized.clone(), Arc::new(hits))),
                    Err(mpsc::TryRecvError::Empty) => return,
                    Err(mpsc::TryRecvError::Disconnected) => self.completed = None,
                }
                self.pending = None;
            }
            if self
                .completed
                .as_ref()
                .is_none_or(|(prev, _)| prev != &normalized)
            {
                self.search(ws, normalized);
                return;
            }
        } else if !words.is_empty() && self.text.is_empty() {
            self.text.extend(ws.items.iter().map(Item::search_text));
        }
        let recent: HashMap<_, _> = self
            .recent
            .iter()
            .enumerate()
            .map(|(i, k)| (k, i))
            .collect();
        for (ci, c) in ws.manifest.services.iter().enumerate() {
            if tree {
                self.rows.push(Row {
                    collection: ci,
                    folder: None,
                    item: None,
                    parent: None,
                    depth: 0,
                    count: 0,
                });
                if collapsed.contains(&c.id) {
                    continue;
                }
            }
            let collection_match =
                words.is_empty() || c.name.to_lowercase().contains(&collection_query);
            let mut hidden = None;
            for (folder, group) in &self.groups[ci] {
                let depth = if folder.is_empty() {
                    0
                } else {
                    folder.split('/').count()
                };
                if tree && !folder.is_empty() {
                    let Some(count) = group.count else { continue };
                    if hidden.is_some_and(|level| level < depth) {
                        continue;
                    }
                    hidden = None;
                    self.rows.push(Row {
                        collection: ci,
                        folder: Some(folder.clone()),
                        item: None,
                        parent: None,
                        depth,
                        count,
                    });
                    if collapsed.contains(&format!("{}/{folder}", c.id)) {
                        hidden = Some(depth);
                        continue;
                    }
                }
                for &parent in &group.items {
                    let cases = self.cases.get(&parent).map_or(&[][..], Vec::as_slice);
                    if tree {
                        let d = &ws.items[parent];
                        if !d.deleted {
                            self.rows.push(Row {
                                collection: ci,
                                folder: None,
                                item: Some(parent),
                                parent: None,
                                depth: depth + 1,
                                count: cases.len(),
                            });
                            if !cases.is_empty() && !collapsed.contains(&format!("case:{}", d.id)) {
                                self.rows.extend(cases.iter().map(|&i| Row {
                                    collection: ci,
                                    folder: None,
                                    item: Some(i),
                                    parent: Some(parent),
                                    depth: depth + 2,
                                    count: 0,
                                }));
                            }
                        }
                        continue;
                    }
                    for &i in std::iter::once(&parent).chain(cases) {
                        let d = &ws.items[i];
                        if d.deleted == (view == 4)
                            && (view != 1 || state.stars.contains(&d.id))
                            && (view != 2 || recent.contains_key(&d.id))
                            && (collection_match
                                || self.completed.as_ref().map_or_else(
                                    || words.iter().all(|word| self.text[i].contains(word)),
                                    |(_, hits)| hits[i],
                                ))
                        {
                            self.rows.push(Row {
                                collection: ci,
                                folder: None,
                                item: Some(i),
                                parent: (i != parent).then_some(parent),
                                depth: 0,
                                count: 0,
                            });
                        }
                    }
                }
            }
        }
        if view == 2 {
            self.rows
                .sort_by_key(|r| r.item.map(|i| recent[&ws.items[i].id]));
        }
        self.matches.extend(self.rows.iter().filter_map(|r| r.item));
    }
}
