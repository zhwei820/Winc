//! 删除分支目录（分支名按 `/` 分出的一层）下的所有分支，先确认。本地目录只删本地分支，未完全
//! 合并的再确认一次才强制删除；远程目录（如 `origin/feature`）只从远程仓库删除，本地分支不动。

use winc_editor::git::BranchDeleted;
use winc_i18n::t;

use super::{Then, split_upstream};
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
    /// 分支目录 `folder` 下能删除的分支，`remote` 说它是不是远程分支一组的目录。
    ///
    /// 本地：不含当前分支，也不含被其他工作树（目录还在或已经不在）签出的分支，git 不允许删除
    /// 它们。远程：目录必须在某个远程仓库之内（`origin/feature`），远程仓库本身（`origin`）不算，
    /// 免得一下删光它的所有分支。
    pub(in crate::app) fn folder_branches(&self, remote: bool, folder: &str) -> Vec<String> {
        let prefix = format!("{folder}/");
        if remote {
            let remotes = &self.git.remotes;
            if remotes.iter().any(|r| r == folder) || split_upstream(folder, remotes).is_none() {
                return Vec::new();
            }
            return (self.git.branches.iter())
                .filter(|b| b.remote && b.name.starts_with(&prefix))
                .map(|b| b.name.clone())
                .collect();
        }
        let held = self.git.held_branches();
        let stale = self.git.stale_branches();
        (self.git.branches.iter())
            .filter(|b| !b.remote && !b.current && b.name.starts_with(&prefix))
            .filter(|b| !held.contains(&b.name.as_str()) && !stale.contains(&b.name.as_str()))
            .map(|b| b.name.clone())
            .collect()
    }

    /// 删除分支目录 `folder` 下的分支前先确认，确认框里列出要删的分支。
    pub(in crate::app) fn confirm_delete_branch_folder(&mut self, remote: bool, folder: String) {
        let names = self.folder_branches(remote, &folder);
        if names.is_empty() {
            return;
        }
        if remote {
            return self.confirm_delete_remote_branch_folder(folder, names);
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
        let Some(root) = self.git.root.clone() else {
            return;
        };
        self.show_confirm(&message, &detail, button, move |ok| {
            ok.then(|| UserEvent::GitLogConfirmed(root.clone(), op.clone()))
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
        let Some(root) = self.git.root.clone() else {
            return;
        };
        self.show_confirm(&message, &detail, button, move |ok| {
            ok.then(|| UserEvent::GitLogConfirmed(root.clone(), op.clone()))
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
        let before = self.git.branch.started;
        let label = folder.clone();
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
        self.mark_deleting_folder(before, false, label);
    }

    /// 删除远程分支目录 `folder` 下的远程跟踪分支 `names` 前先确认。
    fn confirm_delete_remote_branch_folder(&mut self, folder: String, names: Vec<String>) {
        let message = t!(
            "git-branch-folder-delete-confirm",
            count = names.len(),
            folder = folder.as_str()
        );
        let detail = t!(
            "git-branch-remote-folder-delete-confirm-detail",
            names = listed(&names)
        );
        let button = t!("git-branch-delete-confirm-button");
        let op = LogConfirmed::DeleteRemoteBranchFolder(folder, names);
        let Some(root) = self.git.root.clone() else {
            return;
        };
        self.show_confirm(&message, &detail, button, move |ok| {
            ok.then(|| UserEvent::GitLogConfirmed(root.clone(), op.clone()))
        });
    }

    /// 在后台逐个从远程仓库删除远程跟踪分支 `names`（`origin/feature/x`），失败的最后一起提示。
    pub(in crate::app) fn run_delete_remote_branch_folder(
        &mut self,
        folder: String,
        names: Vec<String>,
    ) {
        let before = self.git.branch.started;
        let label = folder.clone();
        self.git_operate_then(
            t!("git-op-delete-branch-folder", folder = folder.as_str()),
            move |git, root| {
                // 按操作时仓库里的远程列表拆分名称，不沿用界面缓存。
                let remotes = git.remotes(root, &winc_editor::format::Cancel::default())?;
                let mut failed = Vec::new();
                for name in names {
                    let result = match split_upstream(&name, &remotes) {
                        Some((remote, branch)) => git.delete_remote_branch(root, remote, branch),
                        None => Err(t!("git-no-remote").to_owned()),
                    };
                    if let Err(e) = result {
                        failed.push(format!("{name}: {e}"));
                    }
                }
                if failed.is_empty() {
                    return Ok((String::new(), Then::Nothing));
                }
                let warning = t!(
                    "git-branch-folder-delete-failed",
                    count = failed.len(),
                    errors = failed.join("; ")
                );
                Ok((String::new(), Then::Warn(warning.to_owned())))
            },
        );
        self.mark_deleting_folder(before, true, label);
    }

    /// 操作真的起了（编号不再是 `before`；忙或不在仓库里时不起）才记下正在删除的目录。
    fn mark_deleting_folder(&mut self, before: u64, remote: bool, folder: String) {
        let started = self.git.branch.started;
        if started != before {
            self.git.branch.deleting = Some((started, remote, folder));
        }
    }

    /// 正在后台批量删除分支的目录（是否远程分支一组、目录），分支列表里它的图标换成加载图标。
    pub(crate) fn deleting_branch_folder(&self) -> Option<(bool, &str)> {
        let branch = &self.git.branch;
        let (id, remote, folder) = branch.deleting.as_ref()?;
        (branch.running.is_some() && branch.started == *id).then_some((*remote, folder.as_str()))
    }
}
