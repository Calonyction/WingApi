fn main() {
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=src/desk/app_menu.m");
        // objc2 按类名查找菜单，直接链接目标文件以保留该类。
        for object in cc::Build::new()
            .file("src/desk/app_menu.m")
            .flag("-fobjc-arc")
            .compile_intermediates()
        {
            println!("cargo:rustc-link-arg-bin=wingapi-desktop={}", object.display());
        }
    }
}
