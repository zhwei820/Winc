//! 仓库没有远程时：在自己的 GitHub 账号下创建私有或公开的仓库，加为远程 `origin`，推送当前分支。
//!
//! 仓库经 GitHub 接口创建，令牌的来源与创建 fork 相同（见 [`super::fork`]）。

use std::path::Path;

use winc_editor::git::{Git, Head};
use winc_i18n::t;

use super::branch::Then;
use super::commit::SyncState;
use super::fork::{API_LIMIT, API_TIMEOUT, Created, parse_created, valid_name};
use super::form::{FormKind, FormPlan};
use crate::app::editor::find::ref_name_field;
use crate::app::lifecycle::notice::NoticeAction;
use crate::app::plugins::{
    GithubToken, gh_prefers_ssh, github_authorization, github_token, scrub_github_token,
};
use crate::app::{App, NoticeKind};
use crate::web::{Failure, SecretFailure};
use winc_layout::DialogPart;

/// 新仓库的远程名。
const REMOTE: &str = "origin";

impl App {
    /// 当前分支有提交、仓库没有远程：提交视图的空状态给出「发布到 GitHub…」。
    pub(crate) fn can_publish_to_github(&self) -> bool {
        self.git_sync_state() == SyncState::NoRemote
            // 分支列表还没读到时远程也还没读到。
            && !self.git.branches.is_empty()
            && self.git.status.as_ref().is_some_and(|status| {
                status.operation.is_none()
                    && status.oid.is_some()
                    && matches!(status.head, Some(Head::Branch(_)))
            })
    }

    /// 要推送而仓库没有远程：说明原因，提示上带「发布到 GitHub…」的按钮。
    pub(in crate::app) fn offer_github_publish(&mut self) {
        self.notify_with(
            NoticeKind::Warning,
            t!("git-push-no-remote"),
            NoticeAction::GitPublish,
        );
    }

    /// 打开创建 GitHub 仓库的对话框，名称先填仓库目录的名字，默认私有。
    pub(in crate::app) fn open_github_publish_dialog(&mut self) {
        if self.overlays.form_dialog.is_some() {
            return;
        }
        let Some(root) = self.git.root.as_deref() else {
            self.flash(t!("git-not-a-repository"));
            return;
        };
        let suggested = suggested_name(&winc_editor::display_name(root));
        let mut name = ref_name_field();
        name.set_text(&suggested);
        name.set_caret(suggested.len(), false);
        self.show_form_dialog(FormKind::GithubPublish, name, DialogPart::Branch);
    }

    /// 按名称 `name` 说明能不能创建 GitHub 仓库。
    pub(super) fn github_publish_plan(&self, name: &str) -> FormPlan {
        let name = name.trim();
        let valid = valid_repository_name(name);
        FormPlan {
            problem: (!name.is_empty() && !valid).then(|| t!("git-github-name-invalid").to_owned()),
            problem_in: None,
            confirm: t!("git-form-create"),
            enabled: valid,
            base: String::new(),
            base_enabled: false,
            dir: None,
        }
    }

    /// 提交创建 GitHub 仓库的对话框。
    pub(super) fn submit_github_publish(&mut self) {
        let Some(dialog) = &self.overlays.form_dialog else {
            return;
        };
        let name = dialog.name.text().trim().to_owned();
        let private = dialog.checkout;
        // 没有提交或不在分支上时没有可以发布的分支，只创建仓库并添加远程。
        let push = (self.git.status.as_ref())
            .is_some_and(|s| s.oid.is_some() && matches!(s.head, Some(Head::Branch(_))));
        let what = t!("git-op-github-create", name = name.as_str());
        self.git_operate_then(what, move |git, root| {
            create_and_push(git, root, &name, private, push)
        });
    }
}

/// 创建仓库、加为远程 [`REMOTE`]，`push` 为真时推送当前分支并设为上游。
///
/// 仓库创建以后的步骤失败时返回提醒而不是错误：对话框随之关闭，否则再按一次「创建」只会因为
/// 重名失败。
fn create_and_push(
    git: &Git,
    root: &Path,
    name: &str,
    private: bool,
    push: bool,
) -> Result<(String, Then), String> {
    // 创建之前先查：仓库的配置不可信时在这里就被拒绝；对话框打开期间也可能在别处加了远程。
    if !git.operate(root, &["remote"])?.trim().is_empty() {
        return Err(t!("git-github-has-remote").to_owned());
    }
    let token = github_token().ok_or_else(|| t!("git-fork-no-token").to_owned())?;
    let created = create_repository(&token, name, private)?;
    let url = match gh_prefers_ssh() {
        true => &created.ssh_url,
        false => &created.clone_url,
    };
    let connected = git
        .operate(root, &["remote", "add", "--end-of-options", REMOTE, url])
        .and_then(|_| match push {
            true => git.publish(root, REMOTE).map(drop),
            false => Ok(()),
        });
    Ok(match connected {
        Ok(()) => (created.full_name, Then::Refresh),
        Err(error) => {
            let repo = created.full_name;
            let warning = t!("git-github-partial", repo = repo, error = error);
            (String::new(), Then::Warn(warning))
        }
    })
}

/// 经 GitHub 接口在令牌所属的账号下创建仓库 `name`。
fn create_repository(token: &GithubToken, name: &str, private: bool) -> Result<Created, String> {
    let url = "https://api.github.com/user/repos";
    let header = github_authorization(url, token).ok_or_else(|| t!("net-invalid").to_owned())?;
    let headers = [
        "Accept: application/vnd.github+json",
        "Content-Type: application/json",
        "X-GitHub-Api-Version: 2022-11-28",
    ];
    let body = request_body(name, private);
    let limit = Some(API_LIMIT);
    let response = crate::web::post_secret(url, &headers, &header, &body, API_TIMEOUT, limit)
        .map_err(|failure| match failure {
            SecretFailure::NoCurl => t!("git-github-no-curl").to_owned(),
            SecretFailure::Redirected => t!("net-invalid").to_owned(),
            // 细粒度令牌没有创建仓库的权限时，GitHub 按 403 或 404 回应。
            SecretFailure::Failed(Failure::RateLimited | Failure::NotFound) => {
                t!("git-github-forbidden").to_owned()
            }
            SecretFailure::Failed(Failure::Server) => t!("git-github-rejected").to_owned(),
            SecretFailure::Failed(other) => scrub_github_token(other, token).message(),
        })?;
    parse_created(&response).ok_or_else(|| t!("net-invalid").to_owned())
}

/// 创建仓库的请求体。`name` 已经过 [`valid_repository_name`]，不含需要转义的字符。
fn request_body(name: &str, private: bool) -> String {
    format!(r#"{{"name":"{name}","private":{private}}}"#)
}

/// GitHub 不接受以 `.git` 结尾的仓库名。
fn valid_repository_name(name: &str) -> bool {
    valid_name(name) && !name.to_ascii_lowercase().ends_with(".git")
}

/// 由目录名得到仓库名：不允许的字符换成 `-`；得不出有效的名字（如全是汉字）时为空，由用户填写。
fn suggested_name(folder: &str) -> String {
    let mut name = String::new();
    for c in folder.chars() {
        if c.is_ascii_alphanumeric() || "-_.".contains(c) {
            name.push(c);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_matches('-');
    match valid_repository_name(name) {
        true => name.to_owned(),
        false => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use winc_config::Json;

    use super::*;

    #[test]
    fn folder_names_become_repository_names() {
        assert_eq!(suggested_name("Winc"), "Winc");
        assert_eq!(suggested_name("my  cool app"), "my-cool-app");
        assert_eq!(suggested_name("笔记 notes"), "notes");
        assert_eq!(suggested_name("笔记"), "");
        assert_eq!(suggested_name("bare.git"), "");
    }

    #[test]
    fn request_states_the_visibility() {
        for private in [true, false] {
            let json = Json::parse(&request_body("a.b-c", private)).unwrap();
            assert_eq!(json.get("name").and_then(Json::as_str), Some("a.b-c"));
            assert_eq!(json.get("private").and_then(Json::as_bool), Some(private));
        }
    }
}
