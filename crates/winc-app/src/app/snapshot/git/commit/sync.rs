//! 提交视图中同步、横幅、撤销与修改上一次提交的测试。

use super::*;

/// 上游被删除的分支：已经发布过的提交不能撤销；发布时推到它原来配置的远程，不是排在第一个的远程。
#[test]
fn a_deleted_upstream_keeps_its_commits_and_its_remote() {
    let Some((mut app, root)) = git_app("git-sync-gone", false) else {
        return;
    };
    let bare = |name: &str| root.with_extension(name);
    let (first, wanted) = (bare("gone-a.git"), bare("gone-z.git"));
    for (name, dir) in [("a-fork", &first), ("z-origin", &wanted)] {
        let _ = std::fs::remove_dir_all(dir);
        git_in(&root, &["init", "-q", "--bare", dir.to_str().unwrap()]);
        git_in(&root, &["remote", "add", name, dir.to_str().unwrap()]);
    }
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "one"]);
    git_in(&root, &["push", "-q", "-u", "z-origin", "main"]);
    app.git_refresh();
    app.run_action(Action::ShowCommit);
    git_in(&root, &["commit", "-q", "--allow-empty", "-m", "two"]);
    git_in(&root, &["push", "-q", "z-origin", "main"]);
    git_in(&wanted, &["update-ref", "-d", "refs/heads/main"]);
    git_in(&root, &["update-ref", "-d", "refs/remotes/z-origin/main"]);
    app.git_refresh();
    paint(&mut app);
    let branch = (app.git.branches.iter()).find(|b| b.current).unwrap();
    assert!(branch.upstream.is_none() && branch.gone);
    let oid = app.git.status.as_ref().unwrap().oid.clone().unwrap();
    app.git.commit.last = Some(winc_editor::git::LastCommit {
        oid,
        subject: "two".to_owned(),
        message: String::new(),
        time: 0,
        local: String::new(),
    });
    assert!(app.commit_undoable().is_none());
    app.git.commit.last = None;

    assert_eq!(app.git_sync_state(), SyncState::Publish);
    app.press_commit(CommitTarget::Sync);
    press_alert(&mut app, 0);
    let remote_has = |dir: &Path| {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "--verify", "--quiet", "refs/heads/main"])
            .output()
            .is_ok_and(|o| o.status.success())
    };
    assert!(remote_has(&wanted));
    assert!(!remote_has(&first));

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&wanted);
}

#[test]
fn a_rewritten_branch_is_not_force_pushed_without_confirmation() {
    let Some((mut app, root)) = git_app("git-sync-force", false) else {
        return;
    };
    let remote = root.with_extension("sync-remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "one"]);
    git_in(&root, &["init", "-q", "--bare", remote.to_str().unwrap()]);
    git_in(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git_in(&root, &["push", "-q", "-u", "origin", "main"]);
    let pushed = |root: &Path| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["rev-parse", "origin/main"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git_in(&root, &["commit", "-q", "--amend", "-m", "one, reworded"]);
    let before = pushed(&root);
    app.git_refresh();
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    assert!(matches!(app.git_sync_state(), SyncState::Both { .. }));

    // 同步发现需要强制推送：只用提示框询问，确认按钮标记为危险操作，上游不变。同步本身先确认
    // （见 `App::ask_push`）。
    app.press_commit(CommitTarget::Sync);
    press_alert(&mut app, 0);
    assert_eq!(pushed(&root), before);
    assert!(app.overlays.alert.as_ref().unwrap().buttons[0].destructive);
    // 取消后还是不推送，可以再问一次。
    press_alert(&mut app, 1);
    assert_eq!(pushed(&root), before);
    app.press_commit(CommitTarget::Sync);
    press_alert(&mut app, 0);

    // 确认后才替换上游。
    press_alert(&mut app, 0);
    assert_ne!(pushed(&root), before);
    assert_eq!(app.git_sync_state(), SyncState::InSync);

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&remote);
}

/// 没有远程的仓库：空状态的按钮打开创建 GitHub 仓库的对话框，默认私有；推送时提示同一入口。
/// 不提交对话框：测试机上登录了 `gh` 时会真的创建仓库。
#[test]
fn a_repository_without_a_remote_offers_to_publish_to_github() {
    let Some((mut app, root)) = git_app("git-no-remote", false) else {
        return;
    };
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "one"]);
    app.git_refresh();
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    assert_eq!(app.git_sync_state(), SyncState::NoRemote);
    let offered =
        |app: &App| (app.hits.commit.iter()).any(|(_, target)| *target == CommitTarget::NextStep);
    assert!(offered(&app));

    app.press_commit(CommitTarget::NextStep);
    paint(&mut app);
    let dialog = app.overlays.form_dialog.as_ref().unwrap();
    assert_eq!(dialog.kind, FormKind::GithubPublish);
    assert!(dialog.checkout && app.form_plan(dialog).enabled);
    let (_, private) = app.dialog_layout().options[0];
    app.click_form_dialog(private.x + 4.0, private.y + private.h / 2.0);
    assert!(!app.overlays.form_dialog.as_ref().unwrap().checkout);
    app.edit_field(|field| {
        field.set_text("笔记");
        true
    });
    let dialog = app.overlays.form_dialog.as_ref().unwrap();
    assert!(app.form_plan(dialog).problem.is_some());
    app.close_form_dialog();

    app.run_branch_command(crate::app::MenuCommand::GitPush);
    assert!(app.overlays.form_dialog.is_none());
    assert_eq!(
        app.notices.action(),
        Some(&crate::app::NoticeAction::GitPublish)
    );

    git_in(
        &root,
        &["remote", "add", "origin", "https://example.com/a.git"],
    );
    app.git_refresh();
    paint(&mut app);
    assert_eq!(app.git_sync_state(), SyncState::Publish);
    let _ = std::fs::remove_dir_all(&root);
}

/// 截图：没有远程时的提交视图和创建 GitHub 仓库的对话框。
#[test]
#[ignore]
fn shoot_github_publish() {
    let Some((mut app, root)) = git_app("git-no-remote-shot", false) else {
        return;
    };
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "one"]);
    app.git_refresh();
    app.run_action(Action::ShowCommit);
    shoot(&mut app, "git-no-remote");
    app.press_commit(CommitTarget::NextStep);
    shoot(&mut app, "git-github-publish");
    let _ = std::fs::remove_dir_all(&root);
}
