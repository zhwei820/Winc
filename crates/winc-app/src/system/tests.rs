//! `system` 的测试：远端主机上的路径不交给本机的程序。

use super::*;

#[test]
fn files_on_a_remote_host_are_not_handed_to_local_programs() {
    let target = winc_backend::Target::new("devbox").unwrap();
    let file = winc_backend::virtual_path(&target, b"/home/alice/notes.md");
    let refused = |result: io::Result<()>| {
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Unsupported);
    };
    refused(open_with_default_app(&file));
    refused(open_in_browser(&file));
    refused(reveal_in_file_manager(&file));
    refused(move_to_trash(&file));
    refused(open_terminal(file.parent().unwrap(), None));
}

#[test]
fn a_folder_in_a_wsl_distro_opens_a_terminal_inside_the_distro() {
    // 没有指定终端程序：进入发行版和目录，不以网络路径作为 `cmd.exe` 的当前目录。
    let dir = Path::new(r"\\wsl.localhost\Ubuntu-26.04\home\me\project");
    let (args, cwd) = windows_terminal(dir, None);
    assert_eq!(
        args,
        ["wsl.exe", "-d", "Ubuntu-26.04", "--cd", "/home/me/project"]
    );
    assert_eq!(cwd, None);

    // 指定了终端程序，或目录不在发行版中：仍然在该目录下启动。
    let (args, cwd) = windows_terminal(dir, Some("wt.exe"));
    assert_eq!((args, cwd), (vec!["wt.exe".to_owned()], Some(dir)));
    let local = Path::new(r"C:\code\project");
    let (args, cwd) = windows_terminal(local, None);
    assert_eq!((args, cwd), (vec!["cmd.exe".to_owned()], Some(local)));
}

/// 本机时区的偏移：Unix 秒加上偏移按 UTC 换算，就是本机时区的时间。
#[test]
fn the_local_offset_turns_utc_into_local_time() {
    let secs = 1_797_230_000;
    let offset = local_offset_at(secs);
    let (y, mo, d, h, mi, _) = local_time_at(secs);
    let shifted = crate::app::git::log::local_text(secs, offset);
    assert_eq!(shifted, format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}"));
}

#[test]
fn open_url_distinguishes_unsupported_scheme_from_invalid_address() {
    let scheme = open_url("file:///etc/passwd").unwrap_err();
    assert_eq!(scheme.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(
        scheme.to_string(),
        winc_i18n::t!("common-link-scheme-not-allowed")
    );
    for bad in [
        "https://example.com/a b",
        "https://example.com/\"bad",
        "https://example.com/a\\b",
    ] {
        let err = open_url(bad).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad}");
        assert_eq!(
            err.to_string(),
            winc_i18n::t!("common-link-invalid"),
            "{bad}"
        );
    }
}
