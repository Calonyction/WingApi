//! 每次调用只编译一次所选文件。依赖限同一目录树中的 .proto 和内置标准类型。
use super::native::{LIMIT, hex, unhex};
use crate::api::Result;
use bytes::Bytes;
use protox::{
    Compiler,
    file::{File, FileResolver, GoogleFileResolver},
    prost::Message,
    prost_reflect::{DynamicMessage, MessageDescriptor},
};
use std::{
    cell::Cell,
    io::Read,
    path::{Component, Path, PathBuf},
};

struct Sources {
    root: PathBuf,
    count: Cell<usize>,
    size: Cell<usize>,
}
impl FileResolver for Sources {
    fn open_file(&self, name: &str) -> std::result::Result<File, protox::Error> {
        if name.starts_with("google/protobuf/")
            && let Ok(f) = GoogleFileResolver::new().open_file(name)
        {
            return Ok(f);
        }
        let denied = || protox::Error::file_not_found(name);
        let path = Path::new(name);
        if !name.ends_with(".proto")
            || name.contains(['\\', ':'])
            || path
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
            || self.count.get() >= 64
        {
            return Err(denied());
        }
        let path = self.root.join(path).canonicalize()?;
        if !path.starts_with(&self.root)
            || !path.is_file()
            || path.extension().is_none_or(|ext| ext != "proto")
        {
            return Err(denied());
        }
        let mut src = String::new();
        std::fs::File::open(path)?
            .take((LIMIT + 1) as u64)
            .read_to_string(&mut src)?;
        self.size.set(self.size.get() + src.len());
        self.count.set(self.count.get() + 1);
        if src.len() > LIMIT || self.size.get() > 4 * LIMIT {
            return Err(denied());
        }
        File::from_source(name, &src)
    }
}

#[derive(Default)]
pub struct Codec(Option<(MessageDescriptor, MessageDescriptor)>);
impl Codec {
    pub(super) fn is_hex(&self) -> bool {
        self.0.is_none()
    }
    pub fn reflected(method: protox::prost_reflect::MethodDescriptor) -> Self {
        Self(Some((method.input(), method.output())))
    }
    pub fn load(path: &Path, input: &str, output: &str) -> Result<Self> {
        let path = path.canonicalize().map_err(|_| "无法读取 .proto 文件")?;
        let root = path.parent().ok_or("请选择 .proto 文件")?.to_owned();
        let mut compiler = Compiler::with_file_resolver(Sources {
            root,
            count: Cell::new(0),
            size: Cell::new(0),
        });
        compiler
            .open_file(path.file_name().ok_or("请选择 .proto 文件")?)
            .map_err(|e| format!("无法加载 .proto，请检查语法、引用和大小限制 · {e}"))?;
        let pool = compiler.descriptor_pool();
        let find = |name: &str| {
            pool.get_message_by_name(name.trim().trim_start_matches('.'))
                .ok_or("请填写正确的完整消息类型")
        };
        Ok(Self(Some((find(input)?, find(output)?))))
    }
    pub fn encode(&self, text: &str) -> Result<Bytes> {
        let Some((input, _)) = &self.0 else {
            return unhex(text);
        };
        let value = DynamicMessage::parse_text_format(input.clone(), text)
            .map_err(|_| "请求不符合 Protobuf 文本格式或消息定义")?;
        if value.encoded_len() > LIMIT {
            return Err("消息超过 1 MiB".into());
        }
        Ok(value.encode_to_vec().into())
    }
    pub fn decode(&self, data: Bytes) -> Result<String> {
        let Some((_, output)) = &self.0 else {
            return Ok(hex(&data));
        };
        let value = DynamicMessage::decode(output.clone(), data)
            .map_err(|_| "响应不符合 Protobuf 消息定义")?;
        Ok(value.to_text_format())
    }
}
