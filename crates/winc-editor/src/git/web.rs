//! 远程仓库的网页：由远程地址得出仓库的网址，再拼出提交、分支的网页链接。

/// 托管远程仓库的平台，决定网页链接的写法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forge {
    /// `github.com` 与自建的 GitHub Enterprise。
    GitHub,
    /// `gitlab.com` 与自建的 GitLab。
    GitLab,
    /// `bitbucket.org`。
    Bitbucket,
    /// Gitea、Forgejo（`codeberg.org`）。
    Gitea,
}

impl Forge {
    /// 设置中写的平台名（`github`、`gitlab`、`bitbucket`、`gitea`，不区分大小写）。
    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "github" => Some(Self::GitHub),
            "gitlab" => Some(Self::GitLab),
            "bitbucket" => Some(Self::Bitbucket),
            "gitea" | "forgejo" => Some(Self::Gitea),
            _ => None,
        }
    }
}

/// 远程仓库的网页：平台和仓库首页的网址（`https://host/owner/repo`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRepo {
    /// 托管仓库的平台。
    pub forge: Forge,
    /// 仓库首页的网址，末尾不带 `/`。
    pub base: String,
}

impl WebRepo {
    /// 由远程地址 `url` 得出仓库的网页；`forges` 给出自建平台的域名对应哪种平台，其余按域名
    /// 判断，认不出的按 GitHub 的写法。
    ///
    /// 支持 `https://[user@]host[:port]/owner/repo[.git]`、`ssh://[user@]host[:port]/owner/repo`
    /// 和 `user@host:owner/repo`；本地路径、`file://` 地址没有网页，返回 `None`。
    pub fn of(url: &str, forges: impl Fn(&str) -> Option<Forge>) -> Option<Self> {
        let url = url.trim();
        // 网页的协议：http 的远程沿用 http，其余（https、SSH）都是 https。
        let web = if url.starts_with("http://") {
            "http"
        } else {
            "https"
        };
        let (host, path) = match url.split_once("://") {
            Some((scheme, rest)) => {
                if !matches!(scheme, "https" | "http" | "ssh" | "git" | "git+ssh") {
                    return None;
                }
                let (authority, path) = rest.split_once('/')?;
                let host = authority.rsplit('@').next()?;
                // 网页不在 SSH 的端口上：只有 http(s) 保留端口。
                let host = match scheme {
                    "https" | "http" => host,
                    _ => host.split(':').next()?,
                };
                (host, path)
            }
            None => {
                let (authority, path) = url.split_once(':')?;
                let host = authority.rsplit('@').next()?;
                if host.is_empty() || host.contains(['/', '\\']) || path.starts_with('/') {
                    return None;
                }
                (host, path)
            }
        };
        let host = super::hosts::forge_host(host);
        let path = path.trim_end_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path).trim_matches('/');
        if host.is_empty() || !path.contains('/') {
            return None;
        }
        let name = host.split(':').next().unwrap_or(host).to_ascii_lowercase();
        let forge = forges(&name).unwrap_or_else(|| match name.as_str() {
            "bitbucket.org" => Forge::Bitbucket,
            "codeberg.org" => Forge::Gitea,
            _ if name.contains("gitlab") => Forge::GitLab,
            _ if name.contains("gitea") || name.contains("forgejo") => Forge::Gitea,
            _ => Forge::GitHub,
        });
        Some(Self {
            forge,
            base: format!("{web}://{host}/{path}"),
        })
    }

    /// 提交 `oid` 的网页。
    pub fn commit(&self, oid: &str) -> String {
        let at = match self.forge {
            Forge::GitHub | Forge::Gitea => "commit",
            Forge::GitLab => "-/commit",
            Forge::Bitbucket => "commits",
        };
        format!("{}/{at}/{}", self.base, encode(oid))
    }

    /// 远程分支 `branch`（不带远程名）的网页。
    pub fn branch(&self, branch: &str) -> String {
        let at = match self.forge {
            Forge::GitHub => "tree",
            Forge::GitLab => "-/tree",
            Forge::Bitbucket => "src",
            Forge::Gitea => "src/branch",
        };
        format!("{}/{at}/{}", self.base, encode(branch))
    }

    /// 标签 `tag` 的网页。
    pub fn tag(&self, tag: &str) -> String {
        let at = match self.forge {
            Forge::GitHub => "releases/tag",
            Forge::GitLab => "-/tags",
            Forge::Bitbucket => "src",
            Forge::Gitea => "src/tag",
        };
        format!("{}/{at}/{}", self.base, encode(tag))
    }

    /// 版本 `rev` 中文件 `path`（仓库内的相对路径，以 `/` 分隔）的网页，定位到 `lines`
    /// （从 1 起的首行、末行，含末行），为 `None` 时不定位。
    pub fn file(&self, rev: WebRev, path: &str, lines: Option<(usize, usize)>) -> String {
        let at = match (self.forge, rev) {
            (Forge::GitHub, _) => "blob",
            (Forge::GitLab, _) => "-/blob",
            (Forge::Bitbucket, _) => "src",
            (Forge::Gitea, WebRev::Commit(_)) => "src/commit",
            (Forge::Gitea, WebRev::Branch(_)) => "src/branch",
        };
        let name = match rev {
            WebRev::Commit(name) | WebRev::Branch(name) => name,
        };
        let path = encode(path.trim_start_matches('/'));
        let mut url = format!("{}/{at}/{}/{path}", self.base, encode(name));
        if let Some((start, end)) = lines.filter(|&(start, end)| start > 0 && end >= start) {
            let anchor = match (self.forge, start == end) {
                (Forge::Bitbucket, true) => format!("#lines-{start}"),
                (Forge::Bitbucket, false) => format!("#lines-{start}:{end}"),
                (_, true) => format!("#L{start}"),
                (Forge::GitLab, false) => format!("#L{start}-{end}"),
                (_, false) => format!("#L{start}-L{end}"),
            };
            url.push_str(&anchor);
        }
        url
    }
}

/// 网页链接所指的版本。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebRev<'a> {
    /// 完整的提交号。
    Commit(&'a str),
    /// 远程分支名（不带远程名）。
    Branch(&'a str),
}

impl WebRepo {
    /// GitHub 上从 `owner` 的同名分支 `branch` 向本仓库默认分支发起拉取请求的网页。
    pub fn compare(&self, owner: &str, branch: &str) -> String {
        format!(
            "{}/compare/{}:{}?expand=1",
            self.base,
            encode(owner),
            encode(branch)
        )
    }
}

/// 把分支名、提交号写进网址的路径：保留 `/`，其余不是字母、数字和 `-._~` 的字节按百分号编码。
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tag_tests {
    use super::*;

    #[test]
    fn tag_pages_follow_each_forge() {
        let repo = |forge| WebRepo {
            forge,
            base: "https://host/o/r".to_owned(),
        };
        assert_eq!(
            repo(Forge::GitHub).tag("v1.0"),
            "https://host/o/r/releases/tag/v1.0"
        );
        assert_eq!(
            repo(Forge::GitLab).tag("v1.0"),
            "https://host/o/r/-/tags/v1.0"
        );
        assert_eq!(
            repo(Forge::Gitea).tag("v1.0"),
            "https://host/o/r/src/tag/v1.0"
        );
        assert_eq!(
            repo(Forge::Bitbucket).tag("v1.0"),
            "https://host/o/r/src/v1.0"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_links_cover_all_forges_and_line_ranges() {
        let gh = WebRepo::of("git@github.com:DEEIX-AI/Winc.git", |_| None).unwrap();
        assert_eq!(
            gh.file(WebRev::Commit("abc123"), "src/my file.rs", Some((10, 10))),
            "https://github.com/DEEIX-AI/Winc/blob/abc123/src/my%20file.rs#L10"
        );
        assert_eq!(
            gh.file(WebRev::Commit("abc123"), "src/main.rs", Some((10, 20))),
            "https://github.com/DEEIX-AI/Winc/blob/abc123/src/main.rs#L10-L20"
        );

        let gl = WebRepo::of("https://gitlab.com/team/app.git", |_| None).unwrap();
        assert_eq!(
            gl.file(WebRev::Commit("deadbeef"), "a/b.rs", Some((3, 7))),
            "https://gitlab.com/team/app/-/blob/deadbeef/a/b.rs#L3-7"
        );

        let bb = WebRepo::of("https://bitbucket.org/team/app.git", |_| None).unwrap();
        assert_eq!(
            bb.file(WebRev::Commit("deadbeef"), "a/b.rs", Some((3, 7))),
            "https://bitbucket.org/team/app/src/deadbeef/a/b.rs#lines-3:7"
        );

        let gt = WebRepo::of("https://codeberg.org/team/app.git", |_| None).unwrap();
        assert_eq!(
            gt.file(WebRev::Commit("deadbeef"), "a/b.rs", Some((3, 7))),
            "https://codeberg.org/team/app/src/commit/deadbeef/a/b.rs#L3-L7"
        );
    }
}
