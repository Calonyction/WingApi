//! 目录快照共享单条接口，后台导入和搜索不复制正文或描述。编辑只替换被修改的条目。
use super::*;
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct Catalog(Vec<Arc<Item>>);

impl Catalog {
    pub(super) fn ordered(rows: Vec<Option<Arc<Item>>>) -> Self {
        Self(rows.into_iter().map(Option::unwrap).collect())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get(&self, i: usize) -> Option<&Item> {
        self.0.get(i).map(AsRef::as_ref)
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Item> + DoubleEndedIterator {
        self.0.iter().map(AsRef::as_ref)
    }
    pub fn push(&mut self, item: Item) {
        self.0.push(Arc::new(item));
    }
    pub(super) fn replace(&mut self, i: usize, item: Item) {
        self.0[i] = Arc::new(item);
    }
    pub(super) fn pop(&mut self) -> Option<Item> {
        self.0.pop().map(Arc::unwrap_or_clone)
    }
}

impl std::ops::Index<usize> for Catalog {
    type Output = Item;
    fn index(&self, i: usize) -> &Item {
        &self.0[i]
    }
}
impl std::ops::IndexMut<usize> for Catalog {
    fn index_mut(&mut self, i: usize) -> &mut Item {
        Arc::make_mut(&mut self.0[i])
    }
}
impl<'a> IntoIterator for &'a Catalog {
    type Item = &'a Item;
    type IntoIter = std::iter::Map<std::slice::Iter<'a, Arc<Item>>, fn(&'a Arc<Item>) -> &'a Item>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(AsRef::as_ref)
    }
}
impl Serialize for Catalog {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}
