//! M0 只比较迁移后的接口摘要，发送时另行校验。
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Operation {
    pub name: String,
    pub method: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub path: String,
    pub params: Vec<(String, String)>,
}

pub const PAGE: &str = "/demo/catalog/editions";
pub const PROFILE: &str = "/demo/library/profile";
pub const STREAM: &str = "/lab/events";
pub const LARGE: &str = "/lab/large";
pub const ECHO: &str = "/lab/echo";
pub const LARGE_BYTES: usize = 100 * 1024 * 1024;
pub const PREVIEW_LIMIT: usize = 16 * 1024;

impl Request {
    pub fn new(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            params: Vec::new(),
        }
    }

    /// 只开放进程自身创建的回环服务，路径和参数都不能改变目标。
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.path.as_str(), PAGE | PROFILE | STREAM | LARGE | ECHO) {
            return Err("M0 仅允许左侧列出的本机测试路径".into());
        }
        if self.params.len() > 128
            || self
                .params
                .iter()
                .any(|(k, v)| k.trim().is_empty() || k.len() + v.len() > 4096)
        {
            return Err("参数名不能为空，单行最多 4096 字节，启用项最多 128 条".into());
        }
        Ok(())
    }
}

pub mod api;
