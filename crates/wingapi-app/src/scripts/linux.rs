//! 在读取脚本之前安装系统调用白名单。只限制当前单线程脚本进程，宿主仍可执行已授权的网络请求。
use seccompiler::{BpfProgram, SeccompAction, SeccompFilter};

pub(super) fn isolate() -> super::Result<()> {
    let calls = [
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_readv,
        libc::SYS_writev,
        libc::SYS_close,
        libc::SYS_fstat,
        libc::SYS_lseek,
        libc::SYS_brk,
        libc::SYS_mmap,
        libc::SYS_mprotect,
        libc::SYS_mremap,
        libc::SYS_munmap,
        libc::SYS_madvise,
        libc::SYS_futex,
        libc::SYS_clock_gettime,
        libc::SYS_gettimeofday,
        libc::SYS_getrandom,
        libc::SYS_getpid,
        libc::SYS_gettid,
        libc::SYS_sched_yield,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];
    let program: BpfProgram = SeccompFilter::new(
        calls.into_iter().map(|id| (id, vec![])).collect(),
        SeccompAction::Errno(libc::EPERM as u32),
        SeccompAction::Allow,
        std::env::consts::ARCH
            .try_into()
            .map_err(|_| "脚本隔离不支持当前架构")?,
    )
    .and_then(TryInto::try_into)
    .map_err(|_| "无法生成脚本隔离策略")?;
    seccompiler::apply_filter(&program).map_err(|_| "无法启用 seccomp，已拒绝执行脚本".into())
}

#[test]
fn filter_only_affects_the_worker_thread() {
    std::thread::spawn(|| {
        isolate().unwrap();
        assert_eq!(
            std::fs::File::open("/dev/null").unwrap_err().raw_os_error(),
            Some(libc::EPERM)
        );
        assert_eq!(
            std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap_err()
                .raw_os_error(),
            Some(libc::EPERM)
        );
        assert_eq!(
            std::process::Command::new("/bin/true")
                .status()
                .unwrap_err()
                .raw_os_error(),
            Some(libc::EPERM)
        );
    })
    .join()
    .unwrap();
    std::fs::File::open("/dev/null").unwrap();
}
