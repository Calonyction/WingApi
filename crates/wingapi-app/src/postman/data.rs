//! 测试数据先校验并计数，再逐行执行，不保留请求和数据行的笛卡尔积。
use crate::api::{Result, Vars};
use serde::de::{Deserializer, Error, SeqAccess, Visitor};
use std::{
    fmt,
    fs::File,
    io::{BufRead, BufReader, Read, Seek},
    path::Path,
};

struct Rows<'a>(&'a mut dyn FnMut(Vars) -> Result<()>, Option<String>);
impl<'de> Visitor<'de> for &mut Rows<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON 对象数组")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
        while let Some(row) = seq.next_element::<serde_json::Map<String, serde_json::Value>>()? {
            let vars = row
                .into_iter()
                .map(|(k, v)| {
                    (
                        k,
                        match v {
                            serde_json::Value::String(s) => s,
                            v => v.to_string(),
                        },
                    )
                })
                .collect();
            if let Err(e) = (self.0)(vars) {
                self.1 = Some(e);
                return Err(A::Error::custom("停止读取"));
            }
        }
        Ok(())
    }
}
fn csv(input: &mut impl BufRead, each: &mut impl FnMut(Vars) -> Result<()>) -> Result<()> {
    let mut headers: Vec<String> = vec![];
    let mut row = Vec::new();
    let mut field = Vec::new();
    let (mut quoted, mut closed, mut size) = (false, false, 0);
    for byte in input.bytes().chain([Ok(b'\n')]) {
        let b = byte.map_err(|e| e.to_string())?;
        size += 1;
        if size > 1024 * 1024 || row.len() > 4096 {
            return Err("CSV 单行超过 1 MiB 或 4096 列".into());
        }
        match b {
            b'"' if quoted => {
                quoted = false;
                closed = true;
            }
            b'"' if closed => {
                field.push(b);
                quoted = true;
                closed = false;
            }
            b'"' if field.is_empty() => quoted = true,
            _ if quoted => field.push(b),
            b'\r' => continue,
            b',' | b'\n' => {
                if b == b'\n' && row.is_empty() && !closed && field.is_empty() {
                    size = 0;
                    continue;
                }
                row.push(
                    String::from_utf8(std::mem::take(&mut field)).map_err(|_| "CSV 需要 UTF-8")?,
                );
                closed = false;
                if b == b',' {
                    continue;
                }
                size = 0;
                if headers.is_empty() {
                    if row.iter().any(String::is_empty)
                        || row.iter().collect::<std::collections::BTreeSet<_>>().len() != row.len()
                    {
                        return Err("CSV 列名不能为空或重复".into());
                    }
                    headers = std::mem::take(&mut row);
                } else {
                    if row.len() != headers.len() {
                        return Err("CSV 列数不一致".into());
                    }
                    each(headers.iter().cloned().zip(row.drain(..)).collect())?;
                }
            }
            b'"' => return Err("CSV 引号格式不正确".into()),
            _ if closed => return Err("CSV 引号后应为分隔符".into()),
            _ => field.push(b),
        }
    }
    if quoted {
        return Err("CSV 引号未闭合".into());
    }
    Ok(())
}
// 自动化和压测复用相同的行校验，限制展开后的数据占用。
pub(crate) fn read_rows(path: &Path, limit: usize) -> Result<Vec<Vars>> {
    let mut rows = Vec::new();
    let mut bytes = 0;
    iterations(Some(path), |_, count, row| {
        bytes += row
            .iter()
            .map(|(k, v)| k.len() + v.len() + 96)
            .sum::<usize>();
        if count > limit || bytes > 16 * 1024 * 1024 {
            return Err(format!("测试数据超过 {limit} 行或 16 MiB 内存预算"));
        }
        rows.push(row);
        Ok(())
    })?;
    Ok(rows)
}
pub(super) fn iterations(
    path: Option<&Path>,
    mut run: impl FnMut(usize, usize, Vars) -> Result<()>,
) -> Result<()> {
    let Some(p) = path else {
        return run(0, 1, Vars::new());
    };
    let mut file = File::open(p).map_err(|e| e.to_string())?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
        return Err("请选择 32 MiB 以内的 CSV 或 JSON 数据文件".into());
    }
    let mut count = 0;
    for validate in [true, false] {
        file.rewind().map_err(|e| e.to_string())?;
        let mut input = BufReader::new((&mut file).take(meta.len()));
        if input
            .fill_buf()
            .map_err(|e| e.to_string())?
            .starts_with(&[239, 187, 191])
        {
            input.consume(3)
        }
        let mut index = 0;
        let mut each = |row: Vars| -> Result<()> {
            if row.len() > 4096
                || row.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() > 1024 * 1024
                || index >= 100_000
            {
                return Err("数据超过行数、列数或单行大小上限".into());
            }
            if !validate {
                if index >= count {
                    return Err("数据文件已改变".into());
                }
                run(index, count, row)?;
            }
            index += 1;
            Ok(())
        };
        match p
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "csv" => csv(&mut input, &mut each)?,
            "json" => {
                let mut de = serde_json::Deserializer::from_reader(input);
                let mut rows = Rows(&mut each, None);
                de.deserialize_seq(&mut rows)
                    .and_then(|_| de.end())
                    .map_err(|e| {
                        rows.1.unwrap_or_else(|| {
                            format!("测试数据需要 JSON 对象数组，第 {} 行格式错误", e.line())
                        })
                    })?;
            }
            _ => return Err("数据格式仅支持 CSV 和 JSON".into()),
        }
        if index == 0 {
            return Err("数据文件没有可运行的记录".into());
        }
        if !validate && index != count {
            return Err("数据文件已改变".into());
        }
        count = index;
    }
    Ok(())
}
