//! 「显示全部仓库」的测试：文件选择和操作不改变当前仓库。

use super::*;
use winc_editor::git::Change;

/// 建一个放着两个仓库 `a`、`b` 的目录并打开，各有一个改过的文件和一个未跟踪的文件。
pub(super) fn two_repositories(name: &str, dark: bool) -> Option<(App, PathBuf, PathBuf)> {
    let dir = search_folder(name);
    for repo in ["a", "b"] {
        let repo = dir.join(repo);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/main.rs"), "fn main() { }\n").unwrap();
        if !make_repo(&repo) {
            return None;
        }
    }
    let mut app = app_with(&dir, dark);
    app.config.repository_scan_depth = Some(1);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return None;
    }
    let dir = app.editor.root().unwrap().to_path_buf();
    Some((app, dir.join("a"), dir.join("b")))
}

/// 勾选式下其他仓库的文件有勾选框，默认不勾；勾上的文件随当前仓库的一起提交，各自提交到所在
/// 的仓库，用同一条提交信息。点勾选框不切换仓库。
#[test]
fn checked_files_of_other_repositories_are_committed_alongside() {
    let Some((mut app, a, b)) = two_repositories("git-commit-other-repositories", false) else {
        return;
    };
    // 收起分支一组：测试窗口矮，它占去的一半高度会把其他仓库的行挤到列表外面。
    app.git.commit.branches_folded = true;
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    assert_eq!(app.other_group_state(1, None), None);
    assert_eq!(app.other_checked_count(), 0);
    let subject = |repo: &Path| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["log", "-1", "--format=%s"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let before = subject(&b);

    // 勾上另一个仓库改过的文件：仓库的勾选框成为部分勾选，当前仓库不变，按钮的文件数加一。
    let hit = |app: &App, t: CommitTarget| app.hits.commit.iter().find(|(_, h)| *h == t).unwrap().0;
    let own = app.commit_scope();
    let check = hit(&app, CommitTarget::OtherCheck(1, 0));
    click(&mut app, (check.x + 8.0, check.y + 8.0));
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert_eq!(app.other_group_state(1, None), Some(false));
    assert_eq!(app.other_checked_count(), 1);
    assert_ne!(app.commit_scope(), own);
    // 「提交并推送」的确认框写明另外推送哪个仓库。
    assert_eq!(app.other_commit_names(), ["b"]);

    // 仓库标题行的勾选框：全部勾上，再点一次全部取消。
    paint(&mut app);
    let group = hit(&app, CommitTarget::OtherGroupCheck(1));
    click(&mut app, (group.x + 8.0, group.y + 8.0));
    assert_eq!(app.other_group_state(1, None), Some(true));
    click(&mut app, (group.x + 8.0, group.y + 8.0));
    assert_eq!(app.other_group_state(1, None), None);
    app.press_commit(CommitTarget::OtherCheck(1, 0));

    app.git.commit.message.set_text("两个仓库一起提交");
    app.git_commit();
    assert_eq!(subject(&a), "两个仓库一起提交");
    assert_eq!(subject(&b), "两个仓库一起提交");
    assert_ne!(before, subject(&b));
    assert_eq!(app.other_checked_count(), 0);

    // 没勾的文件留在另一个仓库里，没有被提交。
    assert!(b.join("src/new.rs").exists());
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&b)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "?? src/new.rs");
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

/// 状态栏位置菜单：有未提交的更改的仓库带圆点，干净的仓库不带。
#[test]
fn the_location_menu_marks_repositories_with_pending_changes() {
    let Some((mut app, a, b)) = two_repositories("git-location-menu-pending", false) else {
        return;
    };
    git_in(&a, &["add", "-A"]);
    git_in(&a, &["commit", "-q", "-m", "clean"]);
    app.git_refresh();
    app.git_read_summaries();
    app.poll_git();
    let places = app.location_places();
    let icon = |app: &App, path: &Path| {
        let i = places.iter().position(|p| p.path == path).unwrap();
        app.menu_icon_kind(MenuCommand::StatusPlace(i))
    };
    assert_eq!(icon(&app, &a), None);
    assert_eq!(icon(&app, &b), Some(MenuIcon::Pending));
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

/// 窗口标题（程序坞菜单列出的名字）带当前分支；有未提交的更改时带圆点，提交干净后去掉。
#[test]
fn the_window_title_shows_the_branch_and_pending_changes() {
    let Some((mut app, a, _b)) = two_repositories("git-window-title", false) else {
        return;
    };
    app.git_refresh();
    app.poll_git();
    assert_eq!(app.git.root.as_ref(), Some(&a));
    let branch = app.current_branch_label();
    assert_ne!(branch, "HEAD");
    let title = app.window_title().unwrap();
    assert!(title.contains(&format!("[{branch}]")), "{title}");
    assert!(title.ends_with(" ●"), "{title}");
    git_in(&a, &["add", "-A"]);
    git_in(&a, &["commit", "-q", "-m", "clean"]);
    app.git_refresh();
    app.poll_git();
    let title = app.window_title().unwrap();
    assert!(!title.contains('●'), "{title}");
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

/// 超出读取上限、只有一个工作树的仓库不读状态，位置选择器里也显示分支（取自 `HEAD` 文件）。
#[test]
fn repositories_beyond_the_status_limit_still_show_their_branch() {
    let dir = search_folder("git-location-beyond-limit");
    let count = crate::app::git::SUMMARY_REPOSITORIES + 2;
    for i in 0..count {
        let repo = dir.join(format!("r{i:02}"));
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/main.rs"), "fn main() { }\n").unwrap();
        if !make_repo(&repo) {
            return;
        }
    }
    let mut app = app_with(&dir, false);
    app.config.repository_scan_depth = Some(1);
    app.settings_toggle(Setting::GitModule);
    if git_unusable(&app) {
        return;
    }
    app.git_refresh();
    app.git_read_summaries();
    app.poll_git();
    let places = app.location_places();
    assert_eq!(places.len(), count);
    for place in places.iter() {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&place.path)
            .args(["branch", "--show-current"])
            .output()
            .unwrap();
        let branch = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let head = app.place_state(&place.path).head;
        assert_eq!(
            head.as_deref(),
            Some(branch.as_str()),
            "{}",
            place.path.display()
        );
    }
    let _ = std::fs::remove_dir_all(app.editor.root().unwrap());
}

/// 设为隐藏改动圆点的仓库：有改动也不带圆点，状态栏的位置按钮同样不带；再次切换后恢复。
#[test]
fn a_quiet_repository_shows_no_pending_dot() {
    let Some((mut app, a, b)) = two_repositories("git-location-menu-quiet", false) else {
        return;
    };
    git_in(&a, &["add", "-A"]);
    git_in(&a, &["commit", "-q", "-m", "clean"]);
    app.git_refresh();
    app.git_read_summaries();
    app.poll_git();
    let places = app.location_places();
    let i = places.iter().position(|p| p.path == b).unwrap();
    assert!(app.other_places_pending());
    app.toggle_place_quiet(&b);
    assert_eq!(app.menu_icon_kind(MenuCommand::StatusPlace(i)), None);
    assert!(app.menu_checked(MenuCommand::StatusPlaceQuiet(i)));
    assert!(!app.other_places_pending());
    app.toggle_place_quiet(&b);
    assert_eq!(
        app.menu_icon_kind(MenuCommand::StatusPlace(i)),
        Some(MenuIcon::Pending)
    );
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

/// 文件树不只标记当前仓库：其他仓库的文件夹和其中有变化的文件也显示状态，移除仓库后标记消失。
#[test]
fn the_tree_marks_changes_in_repositories_other_than_the_current_one() {
    let Some((mut app, a, b)) = two_repositories("git-tree-marks-others", false) else {
        return;
    };
    app.git_refresh();
    app.git_read_summaries();
    app.poll_git();
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert_eq!(app.git.change_of(&a.join("src")), Some(Change::Modified));
    let untracked = b.join("src/new.rs");
    assert_eq!(app.git.change_of(&untracked), Some(Change::Untracked));
    assert!(app.git.change_of(&b).is_some(), "仓库的文件夹本身也标记");
    assert!(app.git.change_of(&a).is_some(), "当前仓库的文件夹也一样");

    // 即使当前仓库仍在 a，打开 b 中已修改的文件同样能在行号栏显示改动标记。
    app.run_action(Action::ShowCommit);
    app.open_path(&b.join("src/main.rs"));
    let index = app.editor.active.unwrap();
    let id = app.editor.documents[index].id;
    app.update_line_changes(index);
    app.poll_git();
    app.fresh_line_changes();
    assert_eq!(app.git.root.as_ref(), Some(&a));
    assert!(!app.git.changes.hunks(id).is_empty());

    app.remove_repository(&b);
    assert_eq!(app.git.change_of(&untracked), None);
    let _ = std::fs::remove_dir_all(a.parent().unwrap());
}

/// 两个仓库的文件相对路径完全相同，菜单只能暂存被选中仓库的文件。
#[test]
fn staging_a_selection_in_another_repository_keeps_the_current_index() {
    let Some((mut app, a, b)) = two_repositories("git-other-selection", false) else {
        return;
    };
    app.state.commit_all_repositories = Some(true);
    app.git.commit.set_staging(true);
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    let point = |t| {
        let r = app.hits.commit.iter().find(|(_, hit)| *hit == t).unwrap().0;
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    };
    let current = point(CommitTarget::File(0));
    let first = point(CommitTarget::OtherFile(1, 0));
    let last = point(CommitTarget::OtherFile(1, 1));
    click(&mut app, current);
    app.pointer.modifiers = command_modifiers();
    click(&mut app, first);
    click(&mut app, last);
    assert_eq!(
        app.commit_selection(),
        [b.join("src/main.rs"), b.join("src/new.rs")]
    );
    click(&mut app, last);
    app.pointer.modifiers = winit::keyboard::ModifiersState::SHIFT;
    click(&mut app, first);
    app.pointer.modifiers = Default::default();
    right_click(&mut app, last);
    app.run_menu_command(MenuCommand::CommitCheck(true));
    git_wait(&mut app, |app| !app.git.commit.other_staging_active());
    let staged = |root: &Path| {
        let output = Command::new(git_program())
            .arg("-C")
            .arg(root)
            .args(["diff", "--cached", "--name-only"])
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(
        staged(&b).lines().collect::<Vec<_>>(),
        ["src/main.rs", "src/new.rs"]
    );
    assert!(staged(&a).is_empty());
    assert_eq!(app.git.root.as_ref(), Some(&a));
    std::fs::remove_dir_all(a.parent().unwrap()).unwrap();
}
