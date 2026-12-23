//! 推送到 GitHub 被拒绝（没有写权限）时：在自己的账号下创建 fork，加为远程，把同样的内容推过去。
//!
//! fork 经 GitHub 接口创建，令牌的来源与读取仓库说明相同（见 [`github_token`]）。只认
//! `github.com` 上的远程；GitHub Enterprise 的接口地址不同，不提供。

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use winc_config::Json;
use winc_editor::git::{Forge, Git, Remote, WebRepo};
use winc_i18n::t;

use super::branch::Then;
use super::commit::PushSource;
use crate::app::lifecycle::notice::NoticeAction;
use crate::app::plugins::{GithubToken, github_authorization, github_token, scrub_github_token};
use crate::app::{AlertButton, App, UserEvent};
use crate::web::{Failure, SecretFailure};

/// GitHub 仓库网页的前缀，[`WebRepo::of`] 给出的 `base` 以它开头。
const GITHUB: &str = "https://github.com/";

/// 创建 fork、仓库的接口请求的等待上限（秒）。
pub(super) const API_TIMEOUT: u64 = 30;

/// 接口回应的大小上限（字节）。回应含上游仓库的完整信息，通常几十 KB。
pub(super) const API_LIMIT: u64 = 1 << 20;

/// 等 fork 可以推送的上限。GitHub 在后台复制仓库，大仓库要几十秒；过了上限仍然推送，失败时
/// 再推一次即可（fork 已经在，远程也已加好）。
const READY_WAIT: Duration = Duration::from_secs(60);

/// 查看 fork 是否已可推送的间隔。
const READY_POLL: Duration = Duration::from_secs(2);

/// 被拒绝的推送：要 fork 的 GitHub 仓库，以及要推过去的内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ForkRequest {
    pub(crate) owner: String,
    pub(crate) repo: String,
    /// fork 的地址用 HTTPS，否则用 SSH：与被拒绝的远程相同，已有的凭据才用得上。
    https: bool,
    /// 推送的源：`HEAD`、`refs/heads/<分支>` 或提交号。
    source: String,
    /// 推到 fork 的分支名。
    branch: String,
}

impl ForkRequest {
    fn full_name(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }
}

/// 接口创建的仓库，或创建（找到已有）的 fork。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Created {
    /// 仓库所在的账号。
    login: String,
    /// `<账号>/<仓库名>`。同名仓库已存在时 GitHub 会另起名字，不一定与上游同名。
    pub(super) full_name: String,
    pub(super) clone_url: String,
    pub(super) ssh_url: String,
}

impl App {
    /// 记下这次推送的源 `source`：推送被拒绝后 fork 时推送同样的内容（[`App::fork_offer`]）。
    pub(in crate::app) fn note_push(&mut self, source: &PushSource) {
        let current = (self.git.branches.iter())
            .find(|b| b.current && !b.remote)
            .map(|b| b.name.clone());
        self.git.pushing = match source {
            PushSource::Branch(name) => Some((source.rev(), name.clone())),
            PushSource::Head | PushSource::Commit(_) => current.map(|name| (source.rev(), name)),
        };
    }

    /// 仓库 `root` 中的推送因没有 GitHub 仓库的写权限而失败（失败的说明是 `error`）时，提示上
    /// 「创建 Fork 并推送…」的按钮。
    ///
    /// 只看当前仓库：远程列表只有它的。被拒绝的仓库须是某个远程，地址的协议由它决定。
    pub(in crate::app) fn fork_offer(
        &self,
        root: Option<&Path>,
        error: &str,
    ) -> Option<NoticeAction> {
        if root.is_none() || root != self.git.root.as_deref() {
            return None;
        }
        let (source, branch) = self.git.pushing.clone()?;
        let (owner, repo) = denied_repository(error)?;
        let full_name = format!("{owner}/{repo}");
        let remote = (self.git.remote_list.iter()).find(|r| same_repository(&r.url, &full_name))?;
        Some(NoticeAction::GitFork(Box::new(ForkRequest {
            owner,
            repo,
            https: remote.url.trim().starts_with("http"),
            source,
            branch,
        })))
    }

    /// 「创建 Fork 并推送…」：写明 fork 哪个仓库、推送哪个分支，确认以后进行。
    pub(in crate::app) fn ask_git_fork(&mut self, request: ForkRequest) {
        let message = t!("git-fork-confirm", repo = request.full_name());
        let detail = t!("git-fork-confirm-detail", branch = request.branch.as_str());
        let buttons = vec![
            AlertButton::new(t!("git-fork-confirm-button")),
            AlertButton::cancel(t!("common-cancel")),
        ];
        self.show_alert(&message, &detail, buttons, None, move |choice, _| {
            (choice == 0).then(|| UserEvent::GitFork(Box::new(request.clone())))
        });
    }

    /// 在后台创建 fork、加为远程并推送（[`fork_and_push`]）。
    pub(in crate::app) fn run_git_fork(&mut self, request: ForkRequest) {
        let remotes = self.git.remote_list.clone();
        let what = t!("git-op-fork", repo = request.full_name());
        self.git_operate_then(what, move |git, root| {
            fork_and_push(git, root, &request, &remotes)
        });
    }
}

/// 创建 `request` 的 fork（已有时 GitHub 交回已有的），加为远程（`remotes` 中已有指向它的远程
/// 时用那个），等它可以推送以后推过去，并设为上游。
fn fork_and_push(
    git: &Git,
    root: &Path,
    request: &ForkRequest,
    remotes: &[Remote],
) -> Result<(String, Then), String> {
    let token = github_token().ok_or_else(|| t!("git-fork-no-token").to_owned())?;
    let created = create_fork(&token, &request.owner, &request.repo)?;
    let remote = match remotes
        .iter()
        .find(|r| same_repository(&r.url, &created.full_name))
    {
        Some(found) => found.name.clone(),
        None => {
            let name = free_remote_name(&created.login, remotes);
            let url = match request.https {
                true => &created.clone_url,
                false => &created.ssh_url,
            };
            git.operate(root, &["remote", "add", "--end-of-options", &name, url])?;
            name
        }
    };
    wait_until_ready(git, root, &remote);
    // 推送到某个提交为止时源是提交号，没有可设上游的分支。
    let track = request.source == "HEAD" || request.source.starts_with("refs/heads/");
    let target = (
        request.source.as_str(),
        remote.as_str(),
        request.branch.as_str(),
    );
    let summary = git.push_to(root, target, false, track, None)?;
    let upstream = WebRepo {
        forge: Forge::GitHub,
        base: format!("{GITHUB}{}", request.full_name()),
    };
    let compare = upstream.compare(&created.login, &request.branch);
    Ok((summary, Then::Forked(remote, compare)))
}

/// 经 GitHub 接口创建 `owner/repo` 的 fork。
fn create_fork(token: &GithubToken, owner: &str, repo: &str) -> Result<Created, String> {
    let url = format!("https://api.github.com/repos/{owner}/{repo}/forks");
    let header = github_authorization(&url, token).ok_or_else(|| t!("net-invalid").to_owned())?;
    let headers = [
        "Accept: application/vnd.github+json",
        "X-GitHub-Api-Version: 2022-11-28",
    ];
    let body = crate::web::post_secret(&url, &headers, &header, "{}", API_TIMEOUT, Some(API_LIMIT))
        .map_err(|failure| match failure {
            SecretFailure::NoCurl => t!("git-fork-no-curl").to_owned(),
            // 仓库改过名或换了主人：接口要求重定向，令牌不随重定向发出。
            SecretFailure::Redirected => t!("git-fork-moved").to_owned(),
            SecretFailure::Failed(Failure::RateLimited) => t!("git-fork-forbidden").to_owned(),
            SecretFailure::Failed(Failure::NotFound) => t!("git-fork-not-found").to_owned(),
            SecretFailure::Failed(other) => scrub_github_token(other, token).message(),
        })?;
    parse_created(&body).ok_or_else(|| t!("net-invalid").to_owned())
}

/// 解析创建 fork 或仓库的回应。账号、仓库名不合规，或地址不在 `github.com` 上时返回 `None`：这些
/// 值要写进远程配置和网址。
pub(super) fn parse_created(body: &[u8]) -> Option<Created> {
    let json = Json::parse(std::str::from_utf8(body).ok()?)?;
    let text = |key: &str| json.get(key).and_then(Json::as_str).map(str::to_owned);
    let login = json.get("owner")?.get("login")?.as_str()?.to_owned();
    let full_name = text("full_name")?;
    let (owner, _) = owner_repo(&full_name)?;
    let clone_url = text("clone_url")?;
    let ssh_url = text("ssh_url")?;
    let valid = valid_name(&login)
        && owner.eq_ignore_ascii_case(&login)
        && same_repository(&clone_url, &full_name)
        && same_repository(&ssh_url, &full_name);
    valid.then_some(Created {
        login,
        full_name,
        clone_url,
        ssh_url,
    })
}

/// GitHub 拒绝推送的仓库（`owner`，`repo`），从失败的说明 `error` 中认出。
///
/// 认两种说明：服务器的「Permission to <owner>/<repo>.git denied to <user>.」（HTTPS 与 SSH），
/// 以及 HTTPS 的「unable to access '<地址>': The requested URL returned error: 403」（细粒度令牌
/// 没有写权限时只有这一行写明了地址）。
fn denied_repository(error: &str) -> Option<(String, String)> {
    if let Some((_, rest)) = error.split_once("Permission to ") {
        let (path, _) = rest.split_once(" denied")?;
        return owner_repo(path.strip_suffix(".git").unwrap_or(path));
    }
    let (_, rest) = error.split_once("unable to access '")?;
    let (url, after) = rest.split_once('\'')?;
    if !after.contains("returned error: 403") {
        return None;
    }
    let web = WebRepo::of(url, |_| None)?;
    owner_repo(web.base.strip_prefix(GITHUB)?)
}

/// `owner/repo` 拆成两段；不是恰好两段或含有 GitHub 不允许的字符时返回 `None`。
fn owner_repo(path: &str) -> Option<(String, String)> {
    let (owner, repo) = path.split_once('/')?;
    (valid_name(owner) && valid_name(repo)).then(|| (owner.to_owned(), repo.to_owned()))
}

/// GitHub 的账号名、仓库名只含字母、数字和 `-_.`；`.`、`..` 不是仓库名。
pub(super) fn valid_name(name: &str) -> bool {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    !name.is_empty()
        && name.len() <= 100
        && name.chars().all(allowed)
        && !matches!(name, "." | "..")
}

/// 远程地址 `url` 是否是 `github.com` 上的仓库 `full_name`（不区分大小写，HTTPS 与 SSH 都认）。
fn same_repository(url: &str, full_name: &str) -> bool {
    WebRepo::of(url, |_| None).is_some_and(|web| {
        web.base
            .strip_prefix(GITHUB)
            .is_some_and(|path| path.eq_ignore_ascii_case(full_name))
    })
}

/// fork 的远程名：账号名；已被别的远程占用时依次试 `<账号>-fork`、`<账号>-fork-2`……
fn free_remote_name(login: &str, remotes: &[Remote]) -> String {
    let taken = |name: &str| remotes.iter().any(|r| r.name == name);
    if !taken(login) {
        return login.to_owned();
    }
    (1..)
        .map(|n| match n {
            1 => format!("{login}-fork"),
            n => format!("{login}-fork-{n}"),
        })
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// 等到远程 `remote` 列得出分支（GitHub 复制完了仓库），最多等 [`READY_WAIT`]。
fn wait_until_ready(git: &Git, root: &Path, remote: &str) {
    let deadline = Instant::now() + READY_WAIT;
    loop {
        let listed = git.operate(root, &["ls-remote", "--heads", "--end-of-options", remote]);
        if listed.is_ok_and(|heads| !heads.trim().is_empty()) || Instant::now() >= deadline {
            return;
        }
        thread::sleep(READY_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(name: &str, url: &str) -> Remote {
        Remote {
            name: name.to_owned(),
            url: url.to_owned(),
        }
    }

    #[test]
    fn denial_names_the_repository() {
        let pair = |o: &str, r: &str| Some((o.to_owned(), r.to_owned()));
        let push = "Pushing failed: Permission to Some-Org/the.repo.git denied to me.";
        assert_eq!(denied_repository(push), pair("Some-Org", "the.repo"));
        let https = "unable to access 'https://github.com/o/r.git/': \
                     The requested URL returned error: 403";
        assert_eq!(denied_repository(https), pair("o", "r"));
        let elsewhere = "unable to access 'https://gitlab.com/o/r.git/': \
                         The requested URL returned error: 403";
        assert_eq!(denied_repository(elsewhere), None);
        let not_found = "unable to access 'https://github.com/o/r.git/': \
                         The requested URL returned error: 404";
        assert_eq!(denied_repository(not_found), None);
        assert_eq!(denied_repository("Updates were rejected"), None);
        assert_eq!(denied_repository("Permission to a/b/c.git denied"), None);
    }

    #[test]
    fn remotes_match_by_repository_in_either_protocol() {
        assert!(same_repository("git@github.com:O/R.git", "o/r"));
        assert!(same_repository("https://me@github.com/o/r", "o/r"));
        assert!(same_repository("ssh://git@github.com/o/r.git", "o/r"));
        assert!(!same_repository("https://github.example.com/o/r", "o/r"));
        assert!(!same_repository("https://github.com/o/r2", "o/r"));
    }

    #[test]
    fn fork_remote_avoids_taken_names() {
        let remotes = [
            remote("origin", "x"),
            remote("me", "y"),
            remote("me-fork", "z"),
        ];
        assert_eq!(free_remote_name("you", &remotes), "you");
        assert_eq!(free_remote_name("me", &remotes), "me-fork-2");
    }

    #[test]
    fn created_fork_is_read_from_the_response() {
        let body = br#"{"full_name":"me/r-1","owner":{"login":"me"},
            "clone_url":"https://github.com/me/r-1.git","ssh_url":"git@github.com:me/r-1.git",
            "parent":{"full_name":"o/r"}}"#;
        assert_eq!(
            parse_created(body),
            Some(Created {
                login: "me".to_owned(),
                full_name: "me/r-1".to_owned(),
                clone_url: "https://github.com/me/r-1.git".to_owned(),
                ssh_url: "git@github.com:me/r-1.git".to_owned(),
            })
        );
        let elsewhere = br#"{"full_name":"me/r","owner":{"login":"me"},
            "clone_url":"https://evil.example/me/r.git","ssh_url":"git@github.com:me/r.git"}"#;
        assert_eq!(parse_created(elsewhere), None);
    }

    #[test]
    fn compare_page_targets_the_upstream() {
        let upstream = WebRepo {
            forge: Forge::GitHub,
            base: "https://github.com/o/r".to_owned(),
        };
        assert_eq!(
            upstream.compare("me", "feat/a#1"),
            "https://github.com/o/r/compare/me:feat/a%231?expand=1"
        );
    }
}
