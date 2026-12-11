//! 位置菜单的「AI 提交…」：为当前工作树以外的工作树生成提交信息，确认后提交其全部改动。
//!
//! 生成时读取该工作树的全部改动（含未跟踪的文件）；确认框里可以修改信息，确认后 `git add --all`
//! 再提交。生成期间再次执行即取消；同一时间只为一个工作树生成。

use winc_editor::git::CommitOptions;

use super::*;
use crate::app::TextField;
use crate::app::git::branch::Then;
use crate::app::git::form::FormKind;
use crate::layout::DialogPart;

/// 确认框的内容：在哪个工作树里提交。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorktreeCommit {
    /// 工作树的目录。
    pub path: PathBuf,
    /// 签出的分支；游离时为 `None`。
    pub branch: Option<String>,
    /// 生成时有改动的文件数。
    pub files: usize,
}

/// 后台交回的生成结果：确认框的内容和生成的信息。
pub(in crate::app::git::commit) type Drafted = (WorktreeCommit, String);

impl App {
    /// 为工作树 `path` 生成提交信息，生成后打开确认框；正在为它生成时取消。正在为别的工作树
    /// 生成时取消那一次，改为这一个。
    pub(in crate::app) fn ai_commit_worktree(&mut self, path: PathBuf) {
        if let Some((_, running, cancel)) = self.git.commit.generating.worktree.take() {
            cancel.cancel();
            self.request_redraw();
            if running == path {
                return;
            }
        }
        let Some(setup) = self.generation_setup() else {
            return;
        };
        let generating = &mut self.git.commit.generating;
        let id = generating.take_id();
        let cancel = Cancel::default();
        generating.worktree = Some((id, path.clone(), cancel.clone()));
        let sender = self.git.commit.results.0.clone();
        self.spawn_git(UserEvent::GitCommit, move |tool| {
            let failed = |message| (message, false);
            let result = tool.as_ref().map_err(unusable).map_err(failed);
            let result = result.and_then(|git| draft(git, &path, &setup, &cancel));
            let _ = sender.send(Outcome::WorktreeGenerated(id, result));
        });
        self.request_redraw();
    }

    /// 处理第 `id` 次为工作树生成的结果：成功时打开确认框，失败时提示原因。已取消时丢弃。
    pub(in crate::app::git::commit) fn worktree_generated(
        &mut self,
        id: u64,
        result: Result<Drafted, (String, bool)>,
    ) {
        let generating = &mut self.git.commit.generating;
        if generating.worktree.as_ref().map(|(running, _, _)| *running) != Some(id) {
            return;
        }
        generating.worktree = None;
        self.request_redraw();
        let (form, message) = match result {
            Ok(drafted) => drafted,
            Err((error, certificate)) => return self.generation_failed(error, certificate),
        };
        // 另一个对话框开着：不盖掉它，信息留在提示里。
        if self.overlays.form_dialog.is_some() {
            let name = winc_editor::display_name(&form.path);
            let text = t!("git-ai-commit-dialog-busy", name = name, message = message);
            self.notify(NoticeKind::Info, text);
            return;
        }
        let mut field = TextField::multiline();
        field.set_text(&message);
        let title = field.text().find('\n').unwrap_or(field.text().len());
        field.set_caret(title, false);
        let kind = FormKind::WorktreeCommit(Box::new(form));
        self.show_form_dialog(kind, field, DialogPart::Branch);
    }

    /// 确认框的「提交」：暂存工作树的全部改动，以信息框的内容提交。
    pub(in crate::app::git) fn submit_worktree_commit(&mut self, form: WorktreeCommit) {
        let Some(dialog) = &self.overlays.form_dialog else {
            return;
        };
        let message = dialog.name.text().to_owned();
        let options = CommitOptions {
            amend: false,
            sign_off: self.state.sign_off_repos.contains(&form.path),
            no_verify: false,
        };
        let name = winc_editor::display_name(&form.path).into_owned();
        let what = t!("git-op-ai-commit", name = name.as_str());
        self.git_operate_in(form.path, what.into(), move |git, root| {
            git.operate(root, &["add", "--all"])?;
            let oid = git.commit_with(root, &message, options)?;
            Ok((oid, Then::Refresh))
        });
    }
}

/// 在后台读取工作树 `path` 的全部改动并调用模型。有冲突、有进行中的操作或没有改动时返回原因。
fn draft(
    git: &Git,
    path: &Path,
    setup: &Setup,
    cancel: &Cancel,
) -> Result<Drafted, (String, bool)> {
    let failed = |message| (message, false);
    let status = git.status(path, cancel).map_err(failed)?;
    if status.operation.is_some() || status.entries.iter().any(Entry::conflicted) {
        return Err(failed(t!("git-ai-commit-conflicted").to_owned()));
    }
    if status.entries.is_empty() {
        return Err(failed(t!("git-ai-commit-nothing").to_owned()));
    }
    let (untracked, tracked): (Vec<&Entry>, Vec<&Entry>) =
        status.entries.iter().partition(|e| e.untracked());
    let paths = |list: Vec<&Entry>| list.into_iter().map(|e| e.path.clone()).collect();
    let files = status.entries.len();
    let scope = PendingScope {
        repo: None,
        staged: false,
        tracked: paths(tracked),
        untracked: paths(untracked),
    };
    let changes = changes(git, path, &[scope], cancel).map_err(failed)?;
    let subjects = git
        .recent_subjects(path, RECENT_SUBJECTS, cancel)
        .map_err(failed)?;
    let branch = match status.head {
        Some(Head::Branch(name)) => Some(name),
        _ => None,
    };
    let message = setup.complete(branch.as_deref(), &subjects, &changes, cancel)?;
    let form = WorktreeCommit {
        path: path.to_path_buf(),
        branch,
        files,
    };
    Ok((form, message))
}
