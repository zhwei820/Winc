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

fn head_name(app: &App) -> Option<String> {
    let branch = app.git.branches.iter().find(|b| b.current)?;
    Some(branch.name.clone())
}

/// 有未提交的更改时切换分支：面板关掉，用提示框询问带过去还是储藏，取消时什么都不变。
#[test]
fn switching_with_uncommitted_changes_asks_to_bring_or_stash_them() {
    let Some((mut app, root)) = picker_repo("git-picker-dirty", false) else {
        return;
    };
    std::fs::write(root.join("src/main.rs"), "fn changed() {}\n").unwrap();
    app.git_refresh();
    let ask_for = |app: &mut App, query: &str| {
        app.open_branch_picker(GitAnchor::Branch);
        app.overlays.picker.input.set_text(query);
        app.picker_refresh();
        app.picker_accept();
    };

    // 问的时候还没切换，面板已经关了；取消以后还在原来的分支。
    ask_for(&mut app, "feature/login");
    assert!(!app.overlays.picker.open);
    assert_eq!(head_name(&app).as_deref(), Some("main"));
    assert_eq!(app.overlays.alert.as_ref().unwrap().buttons.len(), 3);
    press_alert(&mut app, 2);
    assert!(app.overlays.alert.is_none());
    assert_eq!(head_name(&app).as_deref(), Some("main"));

    // 带过去：更改还在工作区，分支换了。
    ask_for(&mut app, "feature/login");
    press_alert(&mut app, 0);
    assert_eq!(head_name(&app).as_deref(), Some("feature/login"));
    assert!(!app.git.status.as_ref().unwrap().entries.is_empty());

    // 储藏后切换：工作区干净，储藏多一条。
    let stashes = app.git.stashes.len();
    ask_for(&mut app, "feature/search");
    press_alert(&mut app, 1);
    assert_eq!(head_name(&app).as_deref(), Some("feature/search"));
    let tracked = app
        .git
        .status
        .as_ref()
        .unwrap()
        .entries
        .iter()
        .filter(|e| !e.untracked())
        .count();
    assert_eq!(tracked, 0);
    assert_eq!(app.git.stashes.len(), stashes + 1);
    let _ = std::fs::remove_dir_all(&root);
}

/// 迁移更改：文件在两个分支上内容不同时 git 拒绝切换，储藏、切换后把更改应用到新分支。
#[test]
fn carrying_changes_works_when_git_refuses_the_switch() {
    let Some((mut app, root)) = picker_repo("git-carry", false) else {
        return;
    };
    let file = root.join("a.txt");
    // 目标分支改了文件的开头，当前分支未提交的更改在结尾，两者不冲突。
    let lines: String = (1..=9).map(|i| format!("{i}\n")).collect();
    std::fs::write(&file, &lines).unwrap();
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "base"]);
    git_in(&root, &["switch", "-q", "-c", "other"]);
    std::fs::write(&file, lines.replacen("1\n", "one\n", 1)).unwrap();
    git_in(&root, &["commit", "-q", "-am", "other"]);
    git_in(&root, &["switch", "-q", "main"]);
    std::fs::write(&file, format!("{lines}tail\n")).unwrap();
    app.git_refresh();
    let other = (app.git.branches.iter())
        .find(|b| b.name == "other")
        .unwrap()
        .clone();

    app.switch_branch(other.clone(), false);
    app.git_refresh();
    let current = app.git.branches.iter().find(|b| b.current).unwrap();
    assert_eq!(current.name, "other");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("one\n") && text.ends_with("tail\n"),
        "{text}"
    );
    assert!(app.git.stashes.is_empty(), "应用后不留储藏");

    // 更改与目标分支冲突：已切换，冲突标在工作区，储藏保留，有提示。
    git_in(&root, &["checkout", "-q", "--", "a.txt"]);
    git_in(&root, &["switch", "-q", "main"]);
    std::fs::write(&file, lines.replacen("1\n", "mine\n", 1)).unwrap();
    app.git_refresh();
    app.notices.clear();
    app.switch_branch(other, false);
    app.git_refresh();
    let current = app.git.branches.iter().find(|b| b.current).unwrap();
    assert_eq!(current.name, "other");
    assert!(std::fs::read_to_string(&file).unwrap().contains("<<<<<<<"));
    assert_eq!(app.git.stashes.len(), 1);
    assert!(app.notices.text().is_some_and(|n| n.contains("other")));
    let _ = std::fs::remove_dir_all(&root);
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

/// 储藏本身失败时（合并未完成）报告的是切换失败的原因。
#[test]
fn a_failed_stash_reports_why_the_switch_failed() {
    let Some((mut app, root)) = picker_repo("git-carry-merging", false) else {
        return;
    };
    let file = root.join("a.txt");
    std::fs::write(&file, "base\n").unwrap();
    git_in(&root, &["add", "-A"]);
    git_in(&root, &["commit", "-q", "-m", "base"]);
    git_in(&root, &["switch", "-q", "-c", "other"]);
    std::fs::write(&file, "theirs\n").unwrap();
    git_in(&root, &["commit", "-q", "-am", "theirs"]);
    git_in(&root, &["switch", "-q", "main"]);
    std::fs::write(&file, "mine\n").unwrap();
    git_in(&root, &["commit", "-q", "-am", "mine"]);
    // 合并产生冲突，停在未完成的状态。
    let _ = std::process::Command::new("git")
        .args(["merge", "-q", "other"])
        .current_dir(&root)
        .output();
    app.git_refresh();
    let other = (app.git.branches.iter())
        .find(|b| b.name == "other")
        .unwrap()
        .clone();
    app.notices.clear();
    app.carry_then_checkout(other);
    let notice = app.notices.text().unwrap();
    assert!(!notice.to_lowercase().contains("stash"), "{notice}");
    assert!(app.git.stashes.is_empty());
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

/// 异步推送预览稍后打开对话框时仍带上选定的本地源分支，不会退回当前分支 / `HEAD`。
/// 分支菜单里推送其他分支：确认框以该分支为源、目标是它的上游，确认后推的是它，不是 `HEAD`；
/// 没有上游的分支发布到同名的分支并设为上游，即使没有新的提交。
#[test]
fn pushing_another_branch_pushes_that_branch() {
    use crate::app::git::branch::BranchOp;
    use crate::app::git::commit::PushIntent;
    use crate::app::git::form::{Direction, FormKind, PushSource};
    use crate::app::input::context_menu::MenuCommand;
    use crate::layout::DialogPart;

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
    let target = (form.remote.as_str(), form.target.as_str());
    assert_eq!(target, ("origin", "feature"));
    assert_eq!(form.subjects, ["feature tip"]);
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
    assert_eq!(form.target, "fresh");
    press_alert(&mut app, 0);
    assert_eq!(rev(&remote, "refs/heads/fresh"), rev(&root, "fresh"));
    assert_eq!(rev(&root, "fresh@{upstream}"), rev(&root, "fresh"));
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
fn new_branch_dialog_controls_remote_upstream_tracking() {
    let Some((mut app, root)) = git_app("git-branch-track-option", false) else {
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
    git_in(&root, &["push", "-q", "-u", "origin", "main"]);
    app.git_refresh();

    // 从远程分支新建且取消「跟踪所选远程分支」时，不设置上游。
    app.open_branch_dialog(Some("origin/main".into()), None);
    let layout = app.dialog_layout();
    assert!(
        layout
            .options
            .iter()
            .any(|&(p, _)| p == crate::layout::DialogPart::Track)
    );
    {
        let dialog = app.overlays.form_dialog.as_mut().unwrap();
        dialog.name.set_text("no-track-feat");
        dialog.track = false;
    }
    app.submit_form_dialog();
    app.git_refresh();
    let created = app
        .git
        .branches
        .iter()
        .find(|b| !b.remote && b.name == "no-track-feat")
        .unwrap();
    assert_eq!(created.upstream, None);

    // 勾选「跟踪所选远程分支」时，显式跟踪该远程分支。
    app.open_branch_dialog(Some("origin/main".into()), None);
    {
        let dialog = app.overlays.form_dialog.as_mut().unwrap();
        dialog.name.set_text("tracked-feat");
        dialog.track = true;
    }
    app.submit_form_dialog();
    app.git_refresh();
    let created = app
        .git
        .branches
        .iter()
        .find(|b| !b.remote && b.name == "tracked-feat")
        .unwrap();
    assert_eq!(created.upstream.as_deref(), Some("origin/main"));

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&remote);
}
