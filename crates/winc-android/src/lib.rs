//! winc 的 Android 入口：系统加载 `libwinc.so` 后调用 [`android_main`]。其他平台上为空。

#![cfg(target_os = "android")]

use std::path::Path;

use winit::platform::android::activity::AndroidApp;

/// NativeActivity 在自己的线程上调用的入口。
///
/// 应用没有 `HOME`，配置、状态、缓存按 `HOME` 找：指向应用的私有目录。标准错误没有去处，
/// 改写到私有目录中的 `winc.log`，用 `adb shell run-as <包名> cat files/winc.log` 查看。
#[unsafe(no_mangle)]
#[allow(unsafe_code)] // 导出符号；设置环境变量；重定向标准错误
fn android_main(app: AndroidApp) {
    if let Some(home) = app.internal_data_path() {
        let tmp = home.join("tmp");
        let _ = std::fs::create_dir_all(&tmp);
        // SAFETY: 此时进程中只有系统的线程和本线程，没有其他线程在读写环境变量。
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("TMPDIR", &tmp);
        }
        log_to(&home.join("winc.log"));
    }
    winc_app::run_android(app);
}

/// 把标准输出和标准错误改写到 `path`，覆盖上次运行的内容。
#[allow(unsafe_code)]
fn log_to(path: &Path) {
    use std::os::fd::AsRawFd;
    let Ok(file) = std::fs::File::create(path) else {
        return;
    };
    // SAFETY: `file` 的描述符有效；`dup2` 只替换 1、2 号描述符，`file` 关闭后它们仍然有效。
    unsafe {
        libc::dup2(file.as_raw_fd(), 1);
        libc::dup2(file.as_raw_fd(), 2);
    }
}
