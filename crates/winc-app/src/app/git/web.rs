//! 在浏览器中打开远程仓库里的提交、分支、文件选中行，或复制其网页链接。

use winc_editor::format::Cancel;
use winc_editor::git::{Branch, Forge, WebRepo, WebRev};
use winc_i18n::t;

use super::branch::split_upstream;
use super::log::selected_head_lines;
use crate::app::{App, NoticeKind};

impl App {
    /// 远程 `remote` 的网页；`None` 时取当前分支上游所在的远程，其次是 `origin`，再次是第一个
    /// 远程。远程地址没有网页（本地路径）时为 `None`。
    pub(in crate::app) fn web_repo(&self, remote: Option<&str>) -> Option<WebRepo> {
        let upstream = (self.git.branches.iter())
            .find(|b| b.current && !b.remote)
            .and_then(|b| b.upstream.as_deref())
            .and_then(|u| split_upstream(u, &self.git.remotes))
            .map(|(remote, _)| remote);
        let list = &self.git.remote_list;
        let found = match remote.or(upstream) {
            Some(name) => list.iter().find(|r| r.name == name),
            None => (list.iter().find(|r| r.name == "origin")).or(list.first()),
        }?;
        let forges = &self.config.git_forges;
        WebRepo::of(&found.url, |host| {
            forges.get(host).and_then(|f| Forge::parse(f))
        })
    }

    /// 分支 `branch` 在远程仓库中的网页：远程分支就是它自己，本地分支是它的上游；本地分支没有
    /// 上游时为 `None`。
    pub(in crate::app) fn branch_web_link(&self, branch: &Branch) -> Option<String> {
        let tracked = match branch.remote {
            true => Some(branch.name.as_str()),
            false => branch.upstream.as_deref().or(branch.unmapped.as_deref()),
        }?;
        let (remote, name) = split_upstream(tracked, &self.git.remotes)?;
        Some(self.web_repo(Some(remote))?.branch(name))
    }

    /// 在浏览器中打开当前文件在远程仓库中的网页，定位到所选的几行（命令「Git：在远程仓库中
    /// 打开文件」）。
    ///
    /// 当前分支的提交都已推送时链接到 `HEAD` 提交；有未推送的提交时 `HEAD` 在远程不存在，改为
    /// 上游分支。行号按 `HEAD` 换算。
    pub(in crate::app) fn git_open_file_in_remote(&mut self) {
        self.fresh_line_changes();
        let Some(doc) = self.editor.active() else {
            return;
        };
        let Some(path) = doc.path.clone() else {
            self.flash(t!("git-no-file-in-tab"));
            return;
        };
        // 远程列表只有当前仓库的。
        let relative = (self.repo_of(&path))
            .filter(|(root, _)| self.git.root.as_ref() == Some(root))
            .and_then(|(root, path)| Some(path.strip_prefix(&root).ok()?.to_path_buf()));
        let Some(relative) = relative else {
            self.flash(t!("git-file-outside-repository"));
            return;
        };
        let lines = selected_head_lines(doc, self.git.changes.hunks(doc.id));
        let current = self.git.branches.iter().find(|b| b.current && !b.remote);
        let upstream = (current.filter(|b| b.ahead > 0))
            .and_then(|b| b.upstream.as_deref())
            .and_then(|u| split_upstream(u, &self.git.remotes));
        let head = (self.git.status.as_ref()).and_then(|s| s.oid.clone());
        let (repo, rev) = match (upstream, head.as_deref()) {
            (Some((remote, name)), _) => (self.web_repo(Some(remote)), WebRev::Branch(name)),
            (None, Some(oid)) => (self.web_repo(None), WebRev::Commit(oid)),
            (None, None) => (None, WebRev::Commit("")),
        };
        let Some(repo) = repo else {
            self.flash(t!("git-no-web-remote"));
            return;
        };
        let path = relative.to_string_lossy().replace('\\', "/");
        let url = repo.file(rev, &path, Some(lines));
        self.open_web_link(url, false);
    }

    /// 复制或在浏览器中打开当前文件及选中行在远程仓库（`HEAD` 提交）中的网页链接。
    pub(in crate::app) fn copy_or_open_file_web_link(&mut self, copy: bool) {
        if (self.in_combined_current(|app| app.copy_or_open_file_web_link(copy))).is_some() {
            return;
        }
        let Some((path, (first, last))) = self.active_file_reference() else {
            self.flash(t!("menu-copy-reference-unsaved"));
            return;
        };
        let Some((root, repo_path)) = self.repo_of(&path) else {
            self.flash(t!("git-web-link-no-remote"));
            return;
        };
        let Some(rel) = winc_backend::relative_lossy(&repo_path, &root) else {
            self.flash(t!("git-web-link-untracked"));
            return;
        };
        let rel_posix = rel.replace('\\', "/");
        let Some(git) = self.git.tool.get() else {
            self.flash(t!("git-web-link-untracked"));
            return;
        };
        let repo = if self.git.root.as_deref() == Some(root.as_path()) {
            self.web_repo(None)
        } else {
            let remotes = git
                .remote_urls(&root, &Cancel::default())
                .unwrap_or_default();
            let found = (remotes.iter().find(|r| r.name == "origin")).or(remotes.first());
            let forges = &self.config.git_forges;
            found.and_then(|r| {
                WebRepo::of(&r.url, |host| {
                    forges.get(host).and_then(|f| Forge::parse(f))
                })
            })
        };
        let Some(repo) = repo else {
            self.flash(t!("git-web-link-no-remote"));
            return;
        };
        let oid = match git.head_oid_for_file(&root, &rel_posix, &Cancel::default()) {
            Ok(Some(oid)) => oid,
            Ok(None) => {
                self.flash(t!("git-web-link-untracked"));
                return;
            }
            Err(error) => {
                self.notify(NoticeKind::Error, error);
                return;
            }
        };
        let url = repo.file(
            WebRev::Commit(&oid),
            &rel_posix,
            Some((first + 1, last + 1)),
        );
        let modified = self.editor.active().is_some_and(|d| d.is_dirty())
            || self.git.decorations.contains_key(&path);
        if copy {
            let notice = if modified {
                t!("git-web-link-copied-modified")
            } else {
                t!("git-web-link-copied")
            };
            if self.try_copy_text(url) {
                self.flash(notice);
            }
        } else {
            self.open_web_link(url, false);
        }
    }

    /// 在浏览器中打开网页链接 `url`，`copy` 为真时改为复制到剪贴板。
    pub(in crate::app) fn open_web_link(&mut self, url: String, copy: bool) {
        if copy {
            self.flash(t!("git-web-link-copied"));
            self.set_clipboard(url, false);
        } else if let Err(e) = crate::system::open_url(&url) {
            let reason = e.to_string();
            self.notify(
                NoticeKind::Error,
                t!("git-web-link-failed", error = reason.as_str()),
            );
        }
    }
}
