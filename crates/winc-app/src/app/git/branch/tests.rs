//! 分支操作的测试：提交视图「⋯」里的拉取、分支菜单里的拉取和推送、被占用的分支不能签出到
//! 新工作树。

use super::*;

impl App {
    /// 测试用：在 `root` 里做完了「拉取」，收下结果。
    #[cfg(unix)] // 只有 Unix 上的 Git 测试用到
    pub(in crate::app) fn pulled_in(&mut self, root: &Path) {
        let what = "拉取".to_owned();
        // 换目录之前起的操作：编号比后来起的都小。
        let _ = self.git.branch.results.0.send(Done {
            id: 0,
            root: Some(root.into()),
            what,
            result: Ok((String::new(), Then::Nothing)),
        });
        self.poll_branch_ops();
    }
}

fn branch(name: &str, remote: bool, current: bool, upstream: Option<&str>) -> Branch {
    Branch {
        name: name.to_owned(),
        remote,
        current,
        upstream: upstream.map(str::to_owned),
        gone: false,
        oid: String::new(),
        time: 0,
        local: String::new(),
        ahead: 0,
        behind: 0,
    }
}

#[test]
fn branches_held_by_another_worktree_cannot_go_into_a_new_one() {
    use MenuCommand::GitBranch;
    let branches = [
        branch("main", false, true, None),
        branch("dev", false, false, None),
        branch("feat", false, false, None),
        branch("origin/feat", true, false, None),
        branch("origin/main", true, false, None),
        branch("gone", false, false, None),
    ];
    let items: Vec<MenuEntry> = (0..branches.len())
        .flat_map(|i| {
            branch_ops(
                i,
                &branches,
                &["feat"],
                &["feat"],
                &["gone"],
                false,
                true,
                false,
                &BranchOp::GROUPS,
            )
        })
        .collect();
    // 当前分支、被占用的（远程分支看同名的本地分支，`origin/main` 在 `main` 上）没有「在新
    // 工作树中签出」。
    // 被目录已不在的工作树占着：签出、删除都灰掉（git 不让），要先清理。
    for op in [BranchOp::Checkout, BranchOp::Delete] {
        assert!(items.contains(&MenuEntry::Item(GitBranch(op, 5), false)));
    }
    let offered: Vec<usize> = items
        .iter()
        .filter_map(|e| match e {
            MenuEntry::Item(GitBranch(BranchOp::NewWorktree, i), true) => Some(*i),
            _ => None,
        })
        .collect();
    assert_eq!(offered, [1]);
}

/// 「移除工作树」：只给被能移除的工作树占着、或被目录已不在的工作树占着的本地分支；主工作树或
/// 锁定的工作树占着（`held` 有、`removable` 没有）的、远程分支、忙的时候都不行。
#[test]
fn branches_held_by_a_removable_worktree_offer_removing_it() {
    use MenuCommand::GitBranch;
    let branches = [
        branch("dev", false, true, None),
        branch("feat", false, false, None),
        branch("main", false, false, None),
        branch("gone", false, false, None),
        branch("origin/feat", true, false, None),
        branch("idle", false, false, None),
    ];
    let state = |i: usize, busy: bool| {
        let held = ["feat", "main"];
        let ops = BranchOp::GROUPS;
        let entries = branch_ops(
            i,
            &branches,
            &held,
            &["feat"],
            &["gone"],
            busy,
            true,
            false,
            &ops,
        );
        entries.iter().find_map(|e| match e {
            MenuEntry::Item(GitBranch(BranchOp::RemoveWorktree, _), on) => Some(*on),
            _ => None,
        })
    };
    let states: Vec<_> = (0..branches.len()).map(|i| state(i, false)).collect();
    assert_eq!(states, [None, Some(true), None, Some(true), None, None]);
    assert_eq!(state(1, true), Some(false));
    let sidebar = branch_ops(
        1,
        &branches,
        &["feat"],
        &["feat"],
        &[],
        false,
        true,
        false,
        &BranchOp::SIDEBAR,
    );
    assert!(sidebar.contains(&MenuEntry::Item(
        GitBranch(BranchOp::RemoveWorktree, 1),
        true
    )));
}

/// 本地分支有「拉取」「推送」：没有上游（含上游已被删除）、在其他工作树签出时不能拉取，没有
/// 远程时没有拉取；远程分支没有这两项。
#[test]
fn local_branches_can_be_pulled_and_pushed() {
    use MenuCommand::GitBranch;
    let states = |b: Branch, held: &[&str], busy: bool, remotes: bool| {
        let entries = branch_ops(
            0,
            &[b],
            held,
            &[],
            &[],
            busy,
            remotes,
            false,
            &BranchOp::GROUPS,
        );
        let state = |op| {
            entries.iter().find_map(|e| match e {
                MenuEntry::Item(GitBranch(o, _), on) if *o == op => Some(*on),
                _ => None,
            })
        };
        (state(BranchOp::Pull), state(BranchOp::Push))
    };
    let tracked = || branch("dev", false, false, Some("origin/dev"));
    let mut gone = branch("old", false, false, None);
    gone.gone = true;
    let both = (Some(true), Some(true));
    assert_eq!(states(tracked(), &[], false, true), both);
    assert_eq!(
        states(
            branch("dev", false, true, Some("origin/dev")),
            &[],
            false,
            true
        ),
        both
    );
    assert_eq!(states(gone, &[], false, true), (Some(false), Some(true)));
    assert_eq!(
        states(tracked(), &["dev"], false, true),
        (Some(false), Some(true))
    );
    assert_eq!(
        states(tracked(), &[], true, true),
        (Some(false), Some(false))
    );
    assert_eq!(states(tracked(), &[], false, false), (None, Some(true)));
    let remote = branch("origin/dev", true, false, None);
    assert_eq!(states(remote, &[], false, true), (None, None));
}

#[test]
fn split_upstream_picks_the_longest_remote_prefix() {
    let remotes = ["origin".into(), "my/fork".into()];
    assert_eq!(
        split_upstream("my/fork/feat", &remotes),
        Some(("my/fork", "feat"))
    );
    assert_eq!(
        split_upstream("origin/dev", &remotes),
        Some(("origin", "dev"))
    );
    assert_eq!(split_upstream("other/dev", &remotes), None);
}

/// 网页两项（#1226）：远程仓库有网页、分支在远程仓库里（远程分支，或有上游的本地分支）时才有。
#[test]
fn web_links_are_offered_for_branches_on_the_remote() {
    use MenuCommand::GitBranch;
    let offered = |b: Branch, web: bool| {
        branch_ops(0, &[b], &[], &[], &[], false, true, web, &BranchOp::GROUPS)
            .iter()
            .any(|e| {
                matches!(
                    e,
                    MenuEntry::Item(GitBranch(BranchOp::OpenInBrowser, _), true)
                )
            })
    };
    assert!(offered(
        branch("dev", false, true, Some("origin/dev")),
        true
    ));
    assert!(offered(branch("origin/dev", true, false, None), true));
    assert!(!offered(branch("topic", false, false, None), true));
    assert!(!offered(branch("origin/dev", true, false, None), false));
}

/// 提交视图分支一组的菜单只列切换、拉取、获取、删除、网页和复制名字，按这个顺序分组；当前分支
/// 没有切换和删除，远程分支没有拉取但能获取、切换，没有上游的本地分支不能拉取、获取。
#[test]
fn the_sidebar_menu_lists_only_the_sidebar_ops() {
    let ops = |b: Branch, web: bool| -> Vec<Option<(BranchOp, bool)>> {
        branch_ops(0, &[b], &[], &[], &[], false, true, web, &BranchOp::SIDEBAR)
            .into_iter()
            .map(|e| match e {
                MenuEntry::Item(MenuCommand::GitBranch(op, _), on) => Some((op, on)),
                _ => None,
            })
            .collect()
    };
    use BranchOp::*;
    assert_eq!(
        ops(branch("dev", false, false, Some("origin/dev")), true),
        [
            Some((Checkout, true)),
            None,
            Some((Pull, true)),
            Some((Fetch, true)),
            None,
            Some((Delete, true)),
            None,
            Some((OpenInBrowser, true)),
            None,
            Some((CopyName, true)),
        ]
    );
    assert_eq!(
        ops(branch("main", false, true, Some("origin/main")), false),
        [
            Some((Pull, true)),
            Some((Fetch, true)),
            None,
            Some((CopyName, true))
        ]
    );
    assert_eq!(
        ops(branch("origin/dev", true, false, None), false),
        [
            Some((Checkout, true)),
            None,
            Some((Fetch, true)),
            None,
            Some((Delete, true)),
            None,
            Some((CopyName, true))
        ]
    );
    assert_eq!(
        ops(branch("local", false, false, None), false)[2..4],
        [Some((Pull, false)), Some((Fetch, false))]
    );
}
