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
        unmapped: None,
        oid: String::new(),
        time: 0,
        local: String::new(),
        ahead: 0,
        behind: 0,
    }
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

/// 提交视图分支一组的菜单只列切换、在新工作树中签出、拉取、获取、删除、网页和复制名字，按这个
/// 顺序分组；当前分支没有切换、新工作树和删除，远程分支没有拉取但能获取、切换、签出到新工作树，
/// 没有上游的本地分支不能拉取、获取；配了上游但获取规则不含它的可以。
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
            Some((NewWorktree, true)),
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
            Some((NewWorktree, true)),
            None,
            Some((Fetch, true)),
            None,
            Some((Delete, true)),
            None,
            Some((CopyName, true))
        ]
    );
    assert_eq!(
        ops(branch("local", false, false, None), false)[3..5],
        [Some((Pull, false)), Some((Fetch, false))]
    );
    // 获取规则不含上游（单分支克隆）：按配置拉取、获取，也有网页。
    let unmapped = Branch {
        unmapped: Some("origin/task/x".into()),
        ..branch("task/x", false, true, None)
    };
    assert_eq!(
        ops(unmapped, true),
        [
            Some((Pull, true)),
            Some((Fetch, true)),
            None,
            Some((OpenInBrowser, true)),
            None,
            Some((CopyName, true))
        ]
    );
}

/// 标签一组展开时只列最近的 10 个，计数仍是全部；搜索时列出全部命中的。
#[test]
fn the_tag_group_lists_only_the_latest_tags() {
    use super::picker::{BranchList, BranchRow, branch_rows};
    let tags: Vec<String> = (0..15).map(|i| format!("v1.{i}")).collect();
    let rows = |text: &str| {
        // 平时收起的标签组手动展开；搜索时默认展开，折叠状态另记。
        let toggled: std::collections::HashSet<(bool, String)> =
            (text.is_empty().then(|| (false, String::new())).into_iter()).collect();
        let query = crate::app::input::palette::needle(text);
        branch_rows(&BranchList {
            branches: &[],
            recent: &[],
            query: &query,
            text,
            toggled: &toggled,
            tags: &tags,
            favorites: &[],
        })
    };
    let listed = |rows: &[BranchRow]| {
        let count = rows.iter().find_map(|r| match r {
            BranchRow::Tags { count, .. } => Some(*count),
            _ => None,
        });
        let shown: Vec<usize> = (rows.iter())
            .filter_map(|r| match r {
                BranchRow::Tag(i) => Some(*i),
                _ => None,
            })
            .collect();
        (count, shown)
    };
    assert_eq!(listed(&rows("")), (Some(15), (0..10).collect()));
    let (count, shown) = listed(&rows("v1.1"));
    assert_eq!(count, Some(shown.len()));
    assert!(shown.contains(&11));
}

/// 标签菜单：远程有网页时有「在浏览器中打开」「复制网页链接」，没有网页时不列。
#[test]
fn tag_menus_open_the_tag_in_the_browser_only_with_a_web_remote() {
    let has = |web: bool| {
        tag_ops(0, false, web).iter().any(|e| {
            *e == MenuEntry::Item(MenuCommand::PickerTag(Some(TagOp::OpenInBrowser), 0), true)
        })
    };
    assert!(has(true));
    assert!(!has(false));
}
