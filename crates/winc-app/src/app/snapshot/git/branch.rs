//! 分支菜单与新建分支对话框的测试：新建、切换、推送、删除，以及远程分支与提交并推送。

use super::*;
use crate::app::GitAnchor;
use crate::app::git::branch::picker::BranchRow;
use crate::app::git::commit::CommitTarget;

/// 分支选择器测试用的仓库：`feature/login`、`feature/search`、`fix/one` 三个分支，当前在 `main`。
fn picker_repo(name: &str, dark: bool) -> Option<(App, PathBuf)> {
    let (mut app, root) = git_app_in(name, false, dark)?;
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "all"]);
    for branch in ["feature/login", "feature/search", "fix/one"] {
        git_in(&root, &["branch", branch]);
    }
    app.git_refresh();
    app.run_action(Action::ShowCommit);
    paint(&mut app);
    Some((app, root))
}

/// 只有未跟踪的文件阻止切换：选分支时不询问，切换后文件内容在储藏里，并提示无法应用。
#[test]
fn an_untracked_file_in_the_way_is_stashed_and_reported() {
    let Some((mut app, root)) = picker_repo("git-carry-untracked", false) else {
        return;
    };
    let file = root.join("new.txt");
    git_in(&root, &["switch", "-q", "-c", "other"]);
    std::fs::write(&file, "theirs\n").unwrap();
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "other"]);
    git_in(&root, &["switch", "-q", "main"]);
    std::fs::write(&file, "mine\n").unwrap();
    app.git_refresh();
    let other = (app.git.branches.iter())
        .find(|b| b.name == "other")
        .unwrap()
        .clone();

    let other = (app.git.branches.iter()).position(|b| b.name == other.name);
    app.pick_branch(other.unwrap());
    app.git_refresh();
    let current = app.git.branches.iter().find(|b| b.current).unwrap();
    assert_eq!(current.name, "other");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs\n");
    assert_eq!(app.git.stashes.len(), 1, "无法恢复的内容保留在储藏里");
    // 工作区没有冲突标记，提示不能说有。
    let conflict = winc_i18n::t!("git-switch-carry-conflict", branch = "other");
    assert_ne!(app.notices.text(), Some(conflict.as_str()));
    assert!(!app.notices.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// 储藏并签出失败时把更改恢复回来，错误里写明。
#[test]
fn a_failed_switch_restores_the_stashed_changes() {
    let Some((mut app, root)) = picker_repo("git-stash-restore", false) else {
        return;
    };
    let file = root.join("a.txt");
    std::fs::write(&file, "changed\n").unwrap();
    app.git_refresh();
    let changed = app.git.status.as_ref().unwrap().entries.len();
    assert!(changed > 0);
    let mut missing = (app.git.branches.iter())
        .find(|b| b.name == "fix/one")
        .unwrap()
        .clone();
    missing.name = "no-such-branch".to_owned();
    app.stash_then_checkout(missing);
    app.git_refresh();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed\n");
    assert!(app.git.stashes.is_empty());
    assert_eq!(app.git.status.as_ref().unwrap().entries.len(), changed);
    let _ = std::fs::remove_dir_all(&root);
}

/// 储藏并签出时没有可储藏的内容、签出又失败：原有的储藏不动。
#[test]
fn a_failed_switch_with_nothing_to_stash_keeps_old_stashes() {
    let Some((mut app, root)) = picker_repo("git-stash-clean", false) else {
        return;
    };
    let file = root.join("a.txt");
    let committed = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, "kept\n").unwrap();
    git_in(&root, &["stash", "push", "-q", "--include-untracked"]);
    app.git_refresh();
    let mut missing = (app.git.branches.iter())
        .find(|b| b.name == "fix/one")
        .unwrap()
        .clone();
    missing.name = "no-such-branch".to_owned();
    app.stash_then_checkout(missing);
    app.git_refresh();
    assert_eq!(app.git.stashes.len(), 1);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), committed);
    let _ = std::fs::remove_dir_all(&root);
}

/// 推送按预览中的源和目标写入。发布新分支时设置上游，评审提交不能改写远端分支。
#[test]
fn push_uses_the_confirmed_source_and_target() {
    use crate::app::git::branch::BranchOp;
    use crate::app::git::commit::PushIntent;
    use crate::app::git::form::{Direction, FormKind, PushSource};
    use crate::app::input::context_menu::MenuCommand;
    use winc_layout::DialogPart;

    let Some((mut app, root)) = git_app("git-push-other-branch", false) else {
        return;
    };
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "base"]);
    let remote = root.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    git_in(
        root.parent().unwrap(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    git_in(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git_in(&root, &["push", "-u", "-q", "origin", "HEAD:main"]);
    git_in(&root, &["branch", "fresh"]);
    git_in(&root, &["switch", "-q", "-c", "feature"]);
    git_in(&root, &["push", "-u", "-q", "origin", "HEAD:feature"]);
    git_in(
        &root,
        &["commit", "-q", "--allow-empty", "-m", "feature tip"],
    );
    git_in(&root, &["switch", "-q", "main"]);
    git_in(&root, &["commit", "-q", "--allow-empty", "-m", "on main"]);
    let rev = |dir: &Path, name: &str| {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "--verify", "-q", name])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let push = |app: &mut App, name: &str| {
        app.git_refresh();
        let index = (app.git.branches.iter())
            .position(|b| b.name == name && !b.remote)
            .unwrap();
        choose_in_branch_menu(app, MenuCommand::GitBranch(BranchOp::Push, index));
        paint(app);
    };

    push(&mut app, "feature");
    let dialog = app.overlays.form_dialog.as_ref().unwrap();
    let FormKind::Transfer(form) = &dialog.kind else {
        panic!("{:?}", dialog.kind);
    };
    assert_eq!(form.source, PushSource::Branch("feature".into()));
    assert_eq!(form.branch, "feature");
    let target = (form.remote.as_str(), dialog.name.text());
    assert_eq!(target, ("origin", "feature"));
    assert_eq!(form.commits.as_ref().unwrap().subjects, ["feature tip"]);
    // 与推送当前分支相同，可以勾选「不再询问」。
    let options = app.dialog_layout().options;
    assert!(
        options
            .iter()
            .any(|(part, _)| *part == DialogPart::NewWindow)
    );
    press_alert(&mut app, 0);
    assert_eq!(rev(&remote, "refs/heads/feature"), rev(&root, "feature"));

    push(&mut app, "fresh");
    let dialog = app.overlays.form_dialog.as_ref().unwrap();
    let FormKind::Transfer(form) = &dialog.kind else {
        panic!("{:?}", dialog.kind);
    };
    let publish = Direction::Push(PushIntent::Publish("origin".into()));
    assert_eq!(form.direction, publish);
    assert_eq!(dialog.name.text(), "fresh");
    press_alert(&mut app, 0);
    assert_eq!(rev(&remote, "refs/heads/fresh"), rev(&root, "fresh"));
    assert_eq!(rev(&root, "fresh@{upstream}"), rev(&root, "fresh"));

    // 确认前更改配置也不能把评审提交写进远端主分支。
    let base = rev(&remote, "refs/heads/main");
    git_in(
        &root,
        &["config", "remote.origin.push", "HEAD:refs/for/main"],
    );
    app.git_refresh();
    app.push_to();
    git_in(&root, &["config", "--unset", "remote.origin.push"]);
    press_alert(&mut app, 0);
    assert_eq!(rev(&remote, "refs/for/main"), rev(&root, "main"));
    assert_eq!(rev(&remote, "refs/heads/main"), base);
    let _ = std::fs::remove_dir_all(&remote);
    let _ = std::fs::remove_dir_all(&root);
}

/// 本地与远程分支的删除：只有同名且跟踪它的一对可以勾选一并删除；从远程主分支新建的分支以主
/// 分支为上游，删它时不提供删除主分支。未完全合并的二次确认沿用第一次的勾选。
#[test]
fn deleting_a_branch_can_take_its_same_named_pair() {
    use crate::app::git::branch::BranchOp;
    use crate::app::input::context_menu::MenuCommand;

    let Some((mut app, root)) = git_app("git-delete-branch-pair", false) else {
        return;
    };
    let remote = root.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    git_in(
        root.parent().unwrap(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    git_in(&root, &["add", "."]);
    git_in(&root, &["commit", "-q", "-m", "second"]);
    git_in(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git_in(&root, &["push", "-q", "-u", "origin", "main"]);
    git_in(&root, &["branch", "--track", "topic", "origin/main"]);
    git_in(&root, &["switch", "-q", "-c", "side"]);
    git_in(&root, &["push", "-q", "-u", "origin", "side"]);
    git_in(
        &root,
        &["commit", "-q", "--allow-empty", "-m", "local only"],
    );
    git_in(&root, &["switch", "-q", "main"]);
    app.git_refresh();

    let delete = |app: &mut App, name: &str| {
        let index = app
            .git
            .branches
            .iter()
            .position(|b| b.name == name)
            .unwrap();
        choose_in_branch_menu(app, MenuCommand::GitBranch(BranchOp::Delete, index));
    };
    let offers_pair = |app: &mut App| {
        let offered = app.overlays.alert.as_ref().unwrap().suppression.is_some();
        app.overlays.alert = None;
        offered
    };
    delete(&mut app, "topic");
    assert!(!offers_pair(&mut app));
    delete(&mut app, "origin/main");
    assert!(!offers_pair(&mut app));

    // `side` 有只在本地的提交：勾选一并删除后进入二次确认，两边都删掉。
    delete(&mut app, "side");
    app.overlays.alert.as_mut().unwrap().checked = true;
    press_alert(&mut app, 0);
    press_alert(&mut app, 0);
    let names: Vec<_> = app.git.branches.iter().map(|b| b.name.as_str()).collect();
    assert!(
        !names.contains(&"side") && !names.contains(&"origin/side"),
        "{names:?}"
    );

    // 从远程一侧删除，不勾选时本地分支保留。
    git_in(&root, &["branch", "feat"]);
    git_in(&root, &["push", "-q", "-u", "origin", "feat"]);
    app.git_refresh();
    delete(&mut app, "origin/feat");
    assert!(app.overlays.alert.as_ref().unwrap().suppression.is_some());
    press_alert(&mut app, 0);
    let names: Vec<_> = app.git.branches.iter().map(|b| b.name.as_str()).collect();
    assert!(
        names.contains(&"feat") && !names.contains(&"origin/feat"),
        "{names:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&remote);
}

/// 删除本地分支目录下的分支：只删这个目录下的，未完全合并的再确认一次才强制删除。
#[test]
fn deleting_a_branch_folder_deletes_its_branches() {
    use crate::app::input::context_menu::{MenuCommand, MenuTarget};

    let Some((mut app, root)) = picker_repo("git-delete-branch-folder", false) else {
        return;
    };
    git_in(&root, &["switch", "-q", "-c", "feature/wip"]);
    git_in(&root, &["commit", "-q", "--allow-empty", "-m", "wip"]);
    git_in(&root, &["switch", "-q", "main"]);
    app.git_refresh();

    let target = MenuTarget::BranchFolder(false, "feature".into());
    app.open_context_menu(target, (0.0, 0.0));
    app.run_menu_command(MenuCommand::GitDeleteBranchFolder);
    press_alert(&mut app, 0);
    assert_eq!(app.deleting_branch_folder(), None);
    let names: Vec<_> = app.git.branches.iter().map(|b| b.name.as_str()).collect();
    assert!(names.contains(&"feature/wip"), "{names:?}");
    assert!(!names.contains(&"feature/login"), "{names:?}");

    // 未合并的 `feature/wip` 再确认一次才删。
    press_alert(&mut app, 0);
    let names: Vec<_> = app.git.branches.iter().map(|b| b.name.as_str()).collect();
    assert!(
        !names.iter().any(|n| n.starts_with("feature/")) && names.contains(&"fix/one"),
        "{names:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 批量删除分支时，目录行的图标换成加载图标：只在这次删除还在做时算数，忙着别的操作时不记。
#[test]
fn a_branch_folder_shows_loading_while_its_branches_are_deleted() {
    let Some((mut app, root)) = picker_repo("git-delete-branch-folder-loading", false) else {
        return;
    };
    app.git.branch.running = Some("拉取".into());
    app.run_delete_branch_folder("feature".into(), vec!["feature/login".into()], false);
    assert_eq!(app.deleting_branch_folder(), None);

    app.git.branch.running = None;
    app.run_delete_branch_folder("feature".into(), vec!["feature/login".into()], false);
    let (id, ..) = app.git.branch.deleting.clone().unwrap();
    assert_eq!(id, app.git.branch.started);
    // 做完以后不再算数。
    app.poll_branch_ops();
    assert_eq!(app.deleting_branch_folder(), None);

    // 还在做时算数，画出来不出错。
    app.git.branch.running = Some("删除".into());
    assert_eq!(app.deleting_branch_folder(), Some((false, "feature")));
    paint(&mut app);
    app.git.branch.running = None;
    let _ = std::fs::remove_dir_all(&root);
}

/// 删除远程分支目录下的分支：从远程仓库删掉这个目录下的，本地分支和其他目录不动；远程仓库
/// 本身那一层（`origin`）不能整个删。
#[test]
fn deleting_a_remote_branch_folder_deletes_them_on_the_remote() {
    use crate::app::input::context_menu::{MenuCommand, MenuTarget};

    let Some((mut app, root)) = picker_repo("git-delete-remote-branch-folder", false) else {
        return;
    };
    let remote = root.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    git_in(
        root.parent().unwrap(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    git_in(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git_in(&root, &["push", "-q", "origin", "--all"]);
    app.git_refresh();
    assert!(app.folder_branches(true, "origin").is_empty());

    let target = MenuTarget::BranchFolder(true, "origin/feature".into());
    app.open_context_menu(target, (0.0, 0.0));
    app.run_menu_command(MenuCommand::GitDeleteBranchFolder);
    press_alert(&mut app, 0);
    let names: Vec<_> = app.git.branches.iter().map(|b| b.name.as_str()).collect();
    assert!(
        !names.iter().any(|n| n.starts_with("origin/feature/"))
            && names.contains(&"origin/fix/one")
            && names.contains(&"feature/login"),
        "{names:?}"
    );
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&remote);
}

/// 右键远程分支里的远程仓库一层（`fork`）可以设为默认推送远程：写入 `remote.pushDefault`，
/// 推送标签随之去它；已经是默认时这一项不能再点。
#[test]
fn a_remote_folder_can_be_set_as_the_default_remote() {
    use crate::app::git::branch::RemoteOp;
    use crate::app::input::context_menu::{MenuCommand, MenuEntry, MenuTarget};

    let Some((mut app, root)) = picker_repo("git-set-default-remote", false) else {
        return;
    };
    let mut bare = Vec::new();
    for name in ["origin", "fork"] {
        let remote = root.with_extension(format!("{name}.git"));
        let _ = std::fs::remove_dir_all(&remote);
        git_in(
            root.parent().unwrap(),
            &["init", "-q", "--bare", remote.to_str().unwrap()],
        );
        git_in(&root, &["remote", "add", name, remote.to_str().unwrap()]);
        git_in(&root, &["push", "-q", name, "main"]);
        bare.push(remote);
    }
    app.git_refresh();
    let fork = (app.git.remote_list.iter())
        .position(|r| r.name == "fork")
        .unwrap();
    let command = MenuCommand::GitRemote(RemoteOp::SetDefault, fork);

    app.open_context_menu(MenuTarget::BranchFolder(true, "fork".into()), (0.0, 0.0));
    let entries = &app.overlays.context_menu.as_ref().unwrap().entries;
    assert_eq!(entries[0], MenuEntry::Item(command, true));
    app.run_menu_command(command);
    git_wait(&mut app, |app| {
        app.git.push_default.as_deref() == Some("fork")
    });

    let git = app.git.tool.get().unwrap();
    assert_eq!(git.default_remote(&root).unwrap(), "fork");
    app.open_context_menu(MenuTarget::BranchFolder(true, "fork".into()), (0.0, 0.0));
    let entries = &app.overlays.context_menu.as_ref().unwrap().entries;
    assert_eq!(entries[0], MenuEntry::Item(command, false));
    // 侧栏分支一组里，`fork` 一行名字后面淡色写「默认」。
    app.overlays.context_menu = None;
    std::fs::write(root.join("src/main.rs"), "fn changed() {}\n").unwrap();
    app.git_refresh();
    let has_fork = |app: &App| {
        (app.sidebar_branch_rows().iter())
            .any(|r| matches!(r, BranchRow::Folder { remote: true, path, .. } if path == "fork"))
    };
    if !has_fork(&app) {
        let at = (app.sidebar_branch_rows().iter())
            .position(|r| matches!(r, BranchRow::Remotes { .. }))
            .unwrap();
        app.press_commit(CommitTarget::BranchRow(at));
    }
    assert!(has_fork(&app));
    shoot_if_asked(&mut app, "git-default-remote-mark");
    // 远程里面的目录（`fork/feature`）没有这一项。
    app.overlays.context_menu = None;
    let target = MenuTarget::BranchFolder(true, "fork/feature".into());
    app.open_context_menu(target, (0.0, 0.0));
    let entries = &app.overlays.context_menu.as_ref().unwrap().entries;
    assert!(!entries.contains(&MenuEntry::Item(command, true)));
    let _ = std::fs::remove_dir_all(&root);
    for remote in bare {
        let _ = std::fs::remove_dir_all(&remote);
    }
}

/// 提交视图最下面的分支一组：提交卡片紧跟在改动列表下面，分支一组在卡片下面占满剩下的高度；
/// 点分支展开它的提交，点提交展开文件；收起这一组以后卡片回到视图底部。
#[test]
fn the_commit_view_lists_branches_below_the_card() {
    let Some((mut app, root)) = picker_repo("git-sidebar-branches", false) else {
        return;
    };
    std::fs::write(root.join("src/main.rs"), "fn changed() {}\n").unwrap();
    app.git_refresh();
    paint(&mut app);
    let parts = app.commit_parts();
    let (card, branches) = (parts.card.unwrap(), parts.branches.unwrap());
    assert!(parts.list.bottom() <= card.y && card.bottom() <= branches.y);
    assert!((branches.bottom() - app.layout.sidebar.bottom()).abs() < 0.5);
    // 默认占一半高度（侧栏太矮时上面至少留 220）。
    let whole = branches.bottom() - parts.header.y;
    let half = (whole / 2.0).min(whole - 220.0);
    assert!((branches.h - half).abs() < 0.5, "{} {half}", branches.h);

    let row_of = |app: &App, name: &str| {
        app.sidebar_branch_rows().iter().position(|r| match r {
            BranchRow::Branch { index, .. } => app.git.branches[*index].name == name,
            _ => false,
        })
    };
    let main = row_of(&app, "main").unwrap();
    app.press_commit(CommitTarget::BranchRow(main));
    let rows = app.sidebar_branch_rows();
    assert!(matches!(rows[main + 1], BranchRow::TreeCommit { .. }));
    app.press_commit(CommitTarget::BranchRow(main + 1));
    let rows = app.sidebar_branch_rows();
    assert!(rows.iter().any(|r| matches!(r, BranchRow::TreeFile { .. })));

    // 拖过上沿：用拖到的高度；太高时上面至少留一段，太矮时至少露出标题和两行。
    let sidebar = app.commit_parts().branches.unwrap();
    app.git.commit.branches_h = Some(200.0);
    assert!((app.commit_parts().branches.unwrap().h - 200.0).abs() < 0.5);
    app.git.commit.branches_h = Some(10_000.0);
    let tall = app.commit_parts().branches.unwrap();
    assert!(tall.h < sidebar.bottom() - app.commit_parts().header.y);
    app.git.commit.branches_h = Some(0.0);
    assert!(app.commit_parts().branches.unwrap().h > 0.0);
    app.git.commit.branches_h = None;

    app.press_commit(CommitTarget::Branches);
    let parts = app.commit_parts();
    let branches = parts.branches.unwrap();
    assert!(parts.list.h > branches.h);
    // 卡片下面是「上一次提交」一栏（没有时是一个边距），它的下沿就是分支一组的上沿。
    let card = parts.card.unwrap();
    let end = parts
        .undo
        .map_or(card.bottom() + 8.0, |(bar, ..)| bar.bottom());
    assert!((end - branches.y).abs() < 0.5, "{end} {}", branches.y);
    let _ = std::fs::remove_dir_all(&root);
}

/// 分支按钮是开和关：选择器开着时再点一次按钮收起，再点又展开。
#[test]
fn clicking_the_branch_button_again_closes_the_picker() {
    let Some((mut app, _root)) = picker_repo("git-picker-toggle", false) else {
        return;
    };
    let rect = (app.hits.commit.iter())
        .find(|(_, t)| matches!(t, CommitTarget::Branch | CommitTarget::CurrentBranch))
        .map(|(r, _)| *r)
        .unwrap();
    let at = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    click(&mut app, at);
    assert!(app.branch_picker_from(GitAnchor::Branch));
    paint(&mut app);
    click(&mut app, at);
    assert!(!app.overlays.picker.open);
    paint(&mut app);
    click(&mut app, at);
    assert!(app.branch_picker_from(GitAnchor::Branch));
}

#[test]
fn push_dialog_branch_suggestions_respect_visibility_and_selection() {
    use crate::app::git::branch::BranchOp;
    use crate::app::input::context_menu::MenuCommand;
    use winit::keyboard::{Key, NamedKey};

    let Some((mut app, root)) = git_app("git-push-branch-suggestions", false) else {
        return;
    };
    let remote = root.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    git_in(
        root.parent().unwrap(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    git_in(&root, &["add", "."]);
    git_in(&root, &["commit", "-q", "-m", "initial"]);
    git_in(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    for branch in ["feat/find-word", "fix/find-and-push", "fix/find-history"] {
        git_in(&root, &["branch", branch]);
    }
    git_in(
        &root,
        &[
            "push",
            "-q",
            "-u",
            "origin",
            "main",
            "feat/find-word",
            "fix/find-and-push",
            "fix/find-history",
        ],
    );
    app.git_refresh();

    let main = app
        .git
        .branches
        .iter()
        .position(|b| b.name == "main" && !b.remote)
        .unwrap();
    choose_in_branch_menu(&mut app, MenuCommand::GitBranch(BranchOp::Push, main));
    paint(&mut app);

    let trigger = |app: &mut App, text: &str| {
        let dialog = app.overlays.form_dialog.as_mut().unwrap();
        dialog.name.set_text(text);
        app.suggest_branches();
        for _ in 0..100 {
            app.handle_event(UserEvent::GitStatus);
            if app
                .branch_suggestions()
                .is_some_and(|list| !list.hits().is_empty())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        paint(app);
    };

    // 可见时支持方向键选中与回车回填。
    trigger(&mut app, "find");
    assert!(
        app.branch_suggestions()
            .is_some_and(|list| list.rows > 0 && list.hits().len() >= 3)
    );
    let expected = app.branch_suggestions().unwrap().name(0).to_owned();
    assert!(app.branch_suggestion_key(&Key::Named(NamedKey::ArrowDown)));
    assert!(app.branch_suggestion_key(&Key::Named(NamedKey::Enter)));
    assert_eq!(
        app.overlays.form_dialog.as_ref().unwrap().name.text(),
        expected
    );
    assert!(app.branch_suggestions().is_none());

    // 未选中候选项时按 Enter 不拦截，保留用户自己输入的新分支名。
    trigger(&mut app, "find");
    assert!(!app.branch_suggestion_key(&Key::Named(NamedKey::Enter)));
    assert_eq!(
        app.overlays.form_dialog.as_ref().unwrap().name.text(),
        "find"
    );

    // 窗口过窄导致候选列表放不下（rows == 0）时，不静默选中也不吞掉 Escape。
    app.frame.renderer = Some(offscreen(&app, (100.0, 120.0), SCALE));
    app.relayout();
    trigger(&mut app, "find");
    let list = app.branch_suggestions().unwrap();
    assert_eq!(list.rows, 0);
    assert_eq!(list.card, Rect::default());
    assert!(!app.branch_suggestion_key(&Key::Named(NamedKey::ArrowDown)));
    assert_eq!(app.branch_suggestions().unwrap().selected, None);
    assert!(!app.branch_suggestion_key(&Key::Named(NamedKey::Escape)));
    assert!(!app.branch_suggestion_key(&Key::Named(NamedKey::Enter)));

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&remote);
}
