//! 异常退出只恢复项目和内置接口位置，不落盘请求参数、响应或临时请求。
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

pub struct Session {
    file: File,
    saved: [u8; 2],
    pub previous: Option<(usize, Option<usize>)>,
}

impl Session {
    pub fn directory() -> Option<PathBuf> {
        wingapi_app::storage::state_dir()
    }

    pub fn open(folder: &Path) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let mut file = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(folder.join("session-v1"))?;
        file.try_lock()?;
        let mut saved = [255; 2];
        let previous = if file.read_exact(&mut saved).is_ok() && saved[0] <= 1 {
            Some((
                saved[0] as usize,
                (saved[1] != 255).then_some(saved[1] as usize),
            ))
        } else {
            None
        };
        Ok(Self {
            file,
            saved,
            previous,
        })
    }

    pub fn remember(&mut self, project: usize, doc: Option<usize>) -> io::Result<()> {
        let next = [project as u8, doc.map_or(255, |d| d as u8)];
        if self.saved != next {
            self.file.rewind()?;
            self.file.write_all(&next)?;
            self.saved = next;
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = self.file.set_len(0);
        }
        // 显式释放会话锁，避免子进程短暂持有文件句柄时阻止再次打开。
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_location_only() {
        let tmp = std::env::temp_dir().join(format!(
            "wingapi-recovery-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&tmp).unwrap();
        fs::write(tmp.join("session-v1"), [0, 2]).unwrap();
        {
            let mut session = Session::open(&tmp).unwrap();
            assert_eq!(session.previous, Some((0, Some(2))));
            assert!(Session::open(&tmp).is_err());
            session.remember(1, None).unwrap();
            // Windows 文件锁排斥第二个读句柄，直接使用持锁句柄核对落盘内容。
            session.file.rewind().unwrap();
            let mut saved = Vec::new();
            session.file.read_to_end(&mut saved).unwrap();
            assert_eq!(saved, [1, 255]);
        }
        assert_eq!(Session::open(&tmp).unwrap().previous, None);
        fs::remove_file(tmp.join("session-v1")).unwrap();
        fs::remove_dir(tmp).unwrap();
    }
}
