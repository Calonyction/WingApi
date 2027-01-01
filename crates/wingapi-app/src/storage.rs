//! 共享值随清单保存，项目本地值和钥匙串只在执行请求时合并。
use crate::api::{Batch, Result, Vars, Workspace, atomic, read_text};
use crate::hooks::{LocalValues, collection_key, env_key, folder_key};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Storage {
    #[default]
    Project,
    Shared,
    Keychain,
    // 保留旧版仅导入模板的用法。
    Template,
}

impl Storage {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "local" => Ok(Self::Project),
            "shared" => Ok(Self::Shared),
            "keychain" if cfg!(target_os = "macos") => Ok(Self::Keychain),
            "template" => Ok(Self::Template),
            _ => Err("存储方式可选 local、shared、keychain（macOS）或 template".into()),
        }
    }

    // 保留变量名和作用域。普通值在非共享模式下也不能写入项目清单。
    pub fn route(self, b: &mut Batch) -> LocalValues {
        let mut moved = LocalValues::default();
        if !b.supports_variable_storage() || self == Self::Template {
            return moved;
        }
        let mut route = |scope: String, vars: &mut Vars, masked: Vars| {
            if self == Self::Shared {
                vars.extend(masked);
                return;
            }
            if vars.is_empty() {
                return;
            }
            let mut values = Vars::new();
            for (key, value) in vars {
                if !masked.contains_key(key) {
                    values.insert(key.clone(), std::mem::take(value));
                }
            }
            values.extend(masked);
            if self == Self::Keychain {
                moved
                    .keychain
                    .insert(scope.clone(), values.keys().cloned().collect());
            }
            moved.values.insert(scope, values);
        };
        let secrets = b.take_local();
        if let Some(mut c) = b.collection.take() {
            route(collection_key(&c.id), &mut c.variables, secrets);
            for (path, folder) in &mut c.folders {
                route(
                    folder_key(&c.id, path),
                    &mut folder.variables,
                    b.take_local_for(path),
                );
            }
            b.collection = Some(c);
            let mut environments = std::mem::take(&mut b.environments);
            for (name, vars) in &mut environments {
                route(env_key(name), vars, b.take_environment_values(name));
            }
            b.environments = environments;
        } else if let Some((name, vars)) = b.environments.iter_mut().next() {
            route(env_key(name), vars, secrets);
        }
        moved
    }
}

impl LocalValues {
    pub fn overlay(&mut self, other: Self) {
        for (scope, vars) in other.values {
            for key in vars.keys() {
                if let Some(keys) = self.disabled.get_mut(&scope) {
                    keys.remove(key);
                }
                if let Some(keys) = self.keychain.get_mut(&scope) {
                    keys.remove(key);
                }
            }
            self.values.entry(scope).or_default().extend(vars);
        }
        for (scope, keys) in other.keychain {
            self.keychain.entry(scope).or_default().extend(keys);
        }
        for (scope, keys) in other.disabled {
            self.disabled.entry(scope).or_default().extend(keys);
        }
    }

    fn split(mut self) -> (Self, Self) {
        let mut secure = Self::default();
        for (scope, keys) in std::mem::take(&mut self.keychain) {
            if let Some(vars) = self.values.get_mut(&scope) {
                for key in keys {
                    if let Some(value) = vars.remove(&key) {
                        secure
                            .values
                            .entry(scope.clone())
                            .or_default()
                            .insert(key, value);
                    }
                }
            }
        }
        self.values.retain(|_, v| !v.is_empty());
        self.disabled.retain(|_, v| !v.is_empty());
        (self, secure)
    }
}

#[cfg(target_os = "macos")]
const SERVICE: &str = "WingApi · Local Variables";

#[cfg(target_os = "macos")]
pub fn save_local(key: &str, data: &LocalValues) -> Result<()> {
    let bytes = serde_json::to_vec(data).map_err(|_| "无法序列化钥匙串变量")?;
    security_framework::passwords::set_generic_password(SERVICE, key, &bytes)
        .map_err(|_| "钥匙串写入失败，请检查系统授权".into())
}
#[cfg(target_os = "macos")]
pub fn load_local(key: &str) -> Result<LocalValues> {
    let bytes = security_framework::passwords::get_generic_password(SERVICE, key)
        .map_err(|_| "未能读取本机钥匙串，请解锁后重新打开项目")?;
    serde_json::from_slice(&bytes).map_err(|_| "本地变量格式不正确".into())
}
#[cfg(not(target_os = "macos"))]
pub fn save_local(_: &str, _: &LocalValues) -> Result<()> {
    Err("系统钥匙串仅支持 macOS".into())
}
#[cfg(not(target_os = "macos"))]
pub fn load_local(_: &str) -> Result<LocalValues> {
    Err("系统钥匙串仅支持 macOS".into())
}

pub fn state_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("WINGAPI_STATE_DIR") {
        return Some(dir.into());
    }
    // Windows 桌面进程通常没有 HOME，保留已配置的原路径。
    #[cfg(target_os = "windows")]
    if std::env::var_os("HOME").is_none() {
        return std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(|base| PathBuf::from(base).join("WingApi"));
    }
    Some(
        PathBuf::from(std::env::var_os("HOME")?).join(if cfg!(target_os = "macos") {
            "Library/Application Support/WingApi"
        } else {
            ".local/state/wingapi"
        }),
    )
}

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
    file: PathBuf,
    key: String,
    marker: PathBuf,
    disk: LocalValues,
    secure: LocalValues,
}

impl Store {
    pub fn new(ws: &Workspace, dir: &Path) -> Self {
        let key = ws.local_key();
        Self {
            root: ws.root.clone(),
            file: ws
                .root
                .join(".wingapi-local")
                .join(format!("{}.json", ws.manifest.id)),
            marker: dir.join(format!("local-{key}")),
            key,
            disk: LocalValues::default(),
            secure: LocalValues::default(),
        }
    }
    pub fn exists(&self) -> bool {
        self.marker.is_file()
            || self.file.try_exists().unwrap_or(true)
            || self.file.is_symlink()
            || self.root.join(".wingapi-local").is_symlink()
    }
    fn read_file(&self) -> Result<LocalValues> {
        if self.root.join(".wingapi-local").is_symlink() || self.file.is_symlink() {
            return Err("项目本地变量路径不能是符号链接".into());
        }
        if !self
            .file
            .try_exists()
            .map_err(|_| "无法检查项目本地变量文件")?
        {
            return Ok(LocalValues::default());
        }
        let raw = read_text(&self.file)?;
        serde_json::from_str(&raw).map_err(|_| "项目本地变量文件格式错误，未覆盖原文件".into())
    }
    pub fn load(&mut self, read: fn(&str) -> Result<LocalValues>) -> Result<LocalValues> {
        self.disk = self.read_file()?;
        self.secure = if self.marker.is_file() {
            read(&self.key)?
        } else {
            LocalValues::default()
        };
        let mut local = self.disk.clone();
        let mut secure = self.secure.clone();
        secure.keychain = secure
            .values
            .iter()
            .map(|(k, v)| (k.clone(), v.keys().cloned().collect()))
            .collect();
        for (scope, values) in secure.values {
            local.values.entry(scope).or_default().extend(values);
        }
        local.keychain = secure.keychain;
        for (scope, keys) in secure.disabled {
            local.disabled.entry(scope).or_default().extend(keys);
        }
        Ok(local)
    }

    // 忽略规则与变量目录一起创建，即使稍后才初始化 Git 也生效。
    pub fn prepare_dir(&self) -> Result<fs::File> {
        let dir = self.root.join(".wingapi-local");
        if dir.is_symlink() {
            return Err("项目本地变量路径不能是符号链接".into());
        }
        if !dir.exists() {
            let mut opts = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                opts.mode(0o700);
            }
            if let Err(e) = opts.create(&dir)
                && e.kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(e.to_string());
            }
        }
        if dir.is_symlink() || !dir.is_dir() {
            return Err("项目本地变量目录无效".into());
        }
        #[cfg(unix)]
        let lock = fs::File::open(&dir).map_err(|e| e.to_string())?;
        // Windows 无法直接锁定目录，用同一目录下的独立文件协调读写。
        #[cfg(windows)]
        let lock = {
            let path = dir.join(".lock");
            if path.is_symlink() {
                return Err("本地变量锁不能是符号链接".into());
            }
            fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)
                .map_err(|e| e.to_string())?
        };
        // 连续保存时短暂等待，取锁后仍会核对磁盘内容，避免覆盖并发修改。
        wingapi_workspace::project::acquire_file_lock(&lock, false, 30)
            .map_err(|_| "项目本地变量正在写入，请重试")?;
        let ignore = dir.join(".gitignore");
        if ignore.is_symlink() {
            return Err("本地变量的 Git 忽略文件不能是符号链接".into());
        }
        if !ignore.exists() {
            atomic(&ignore, "*\n")?
        }
        if read_text(&ignore)?.trim() != "*" {
            return Err("本地变量目录的 .gitignore 已改变，请检查忽略规则".into());
        }
        if self.root.ancestors().any(|p| p.join(".git").exists()) {
            let git = |args: &[&str]| {
                Command::new("git")
                    .current_dir(&self.root)
                    .arg("--no-optional-locks")
                    .args(args)
                    .output()
                    .map_err(|_| "无法检查项目本地变量的 Git 状态")
            };
            let tracked = git(&["ls-files", "--cached", "--", ".wingapi-local"])?;
            if !tracked.status.success() || !tracked.stdout.is_empty() {
                return Err("项目本地变量目录已被 Git 跟踪或状态不可用，已停止写入".into());
            }
            let path = self
                .file
                .strip_prefix(&self.root)
                .unwrap()
                .to_str()
                .ok_or("本地变量路径无效")?;
            if !git(&["check-ignore", "-q", "--", path])?.status.success() {
                return Err("Git 未忽略项目本地变量，已停止写入".into());
            }
        }
        Ok(lock)
    }

    pub fn save(
        &mut self,
        local: LocalValues,
        write: fn(&str, &LocalValues) -> Result<()>,
    ) -> Result<()> {
        let (disk, secure) = local.split();
        let _guard = if self.disk != disk {
            let guard = self.prepare_dir()?;
            if self.read_file()? != self.disk {
                return Err("项目本地变量已被其他进程修改，请重新打开项目".into());
            }
            Some(guard)
        } else {
            None
        };
        let bytes = if disk != self.disk {
            let data = serde_json::to_string_pretty(&disk).map_err(|_| "无法保存项目本地变量")?;
            if data.len() > 32 * 1024 * 1024 {
                return Err("项目本地变量超过 32 MiB".into());
            }
            Some(data)
        } else {
            None
        };
        if secure != self.secure {
            write(&self.key, &secure)?;
            if !self.marker.exists() {
                atomic(&self.marker, "1")?
            }
        }
        if let Some(bytes) = bytes
            && let Err(e) = atomic(&self.file, &bytes)
        {
            if secure != self.secure && write(&self.key, &self.secure).is_err() {
                return Err("项目本地值保存失败，钥匙串回滚失败，请重新打开项目检查".into());
            }
            return Err(e);
        }
        self.disk = disk;
        self.secure = secure;
        Ok(())
    }
}
