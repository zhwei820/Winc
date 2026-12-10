//! 删除本地分支目录（分支名按 `/` 分出的一层）下的所有分支：先确认，未完全合并的再确认一次才
//! 强制删除。只删本地分支，远程分支不动。

use winc_editor::git::BranchDeleted;
use winc_i18n::t;

use super::Then;
use crate::app::git::log::LogConfirmed;
use crate::app::{App, UserEvent};

/// 确认框里最多列出几个分支名，其余用「…」带过。
const LISTED: usize = 12;

/// 把分支名排成确认框里的一句：太多时只列前 [`LISTED`] 个。
fn listed(names: &[String]) -> String {
    let mut text = names[..names.len().min(LISTED)].join(", ");
    if names.len() > LISTED {
        text.push_str(", …");
    }
    text
}

impl App {
    /// 本地分支目录 `folder` 下能删除的分支：不含当前分支，也不含被其他工作树（目录还在或已经
    /// 不在）签出的分支，git 不允许删除它们。
    pub(in crate::app) fn folder_branches(&self, folder: &str) -> Vec<String> {
        let prefix = format!("{folder}/");
        let held = self.git.held_branches();
        let stale = self.git.stale_branches();
        (self.git.branches.iter())
            .filter(|b| !b.remote && !b.current && b.name.starts_with(&prefix))
            .filter(|b| !held.contains(&b.name.as_str()) && !stale.contains(&b.name.as_str()))
            .map(|b| b.name.clone())
            .collect()
    }

    /// 删除本地分支目录 `folder` 下的分支前先确认，确认框里列出要删的分支。
    pub(in crate::app) fn confirm_delete_branch_folder(&mut self, folder: String) {
        let names = self.folder_branches(&folder);
        if names.is_empty() {
            return;
        }
        let message = t!(
            "git-branch-folder-delete-confirm",
            count = names.len(),
            folder = folder.as_str()
        );
        let detail = t!(
            "git-branch-folder-delete-confirm-detail",
            names = listed(&names)
        );
        let button = t!("git-branch-delete-confirm-button");
        let op = LogConfirmed::DeleteBranchFolder(folder, names, false);
        self.show_confirm(&message, &detail, button, move |ok| {
            ok.then(|| UserEvent::GitLogConfirmed(op.clone()))
        });
    }

    /// 目录 `folder` 下的分支 `names` 未完全合并：确认以后强制删除。
    pub(in crate::app) fn confirm_force_delete_folder(
        &mut self,
        folder: String,
        names: Vec<String>,
    ) {
        let message = t!(
            "git-branch-folder-force-delete-confirm",
            count = names.len(),
            folder = folder.as_str()
        );
        let detail = t!(
            "git-branch-folder-force-delete-confirm-detail",
            names = listed(&names)
        );
        let button = t!("git-branch-force-delete-confirm-button");
        let op = LogConfirmed::DeleteBranchFolder(folder, names, true);
        self.show_confirm(&message, &detail, button, move |ok| {
            ok.then(|| UserEvent::GitLogConfirmed(op.clone()))
        });
    }

    /// 在后台逐个删除目录 `folder` 下的本地分支 `names`；`force` 为假时未完全合并的先留着，全部
    /// 删完再一起询问是否强制删除。
    pub(in crate::app) fn run_delete_branch_folder(
        &mut self,
        folder: String,
        names: Vec<String>,
        force: bool,
    ) {
        self.git_operate_then(
            t!("git-op-delete-branch-folder", folder = folder.as_str()),
            move |git, root| {
                let mut unmerged = Vec::new();
                let mut failed = Vec::new();
                for name in names {
                    match git.delete_branch(root, &name, force) {
                        Ok(BranchDeleted::Done(_)) => {}
                        Ok(BranchDeleted::NeedsForce) => unmerged.push(name),
                        Err(e) => failed.push(format!("{name}: {e}")),
                    }
                }
                let warning = (!failed.is_empty()).then(|| {
                    t!(
                        "git-branch-folder-delete-failed",
                        count = failed.len(),
                        errors = failed.join("; ")
                    )
                    .to_owned()
                });
                Ok(match (unmerged.is_empty(), warning) {
                    (false, warning) => (
                        String::new(),
                        Then::ConfirmForceDeleteFolder(folder, unmerged, warning),
                    ),
                    (true, Some(warning)) => (String::new(), Then::Warn(warning)),
                    (true, None) => (String::new(), Then::Nothing),
                })
            },
        );
    }
}
