//! 分支面板里原地展开的分支：分支下列出它最近的提交，提交下列出它改动的文件，按所在目录分组。
//! 提交和文件在后台读取，读到以前那一层写「正在读取」。

use std::collections::BTreeMap;

use super::*;
use crate::app::git::branch::picker::locals_key;

/// 展开一个分支时最多列出的提交数（个）。
pub(crate) const TREE_COMMITS: usize = 50;

/// 后台读取的一层内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// 分支面板里展开的分支、提交，以及为它们读到的内容。
#[derive(Debug, Default)]
pub(crate) struct BranchTree {
    /// 展开的分支名。
    open: HashSet<String>,
    /// 展开的提交：（分支名，提交号）。同一个提交在两个分支下各自展开。
    open_commits: HashSet<(String, String)>,
    /// 各分支的提交，连同读取时分支指向的提交号：分支移动以后要重读。
    commits: HashMap<String, (String, Load<Vec<Commit>>)>,
    /// 各提交改动的文件。
    files: HashMap<String, Load<Vec<CommitFile>>>,
}

impl BranchTree {
    /// 分支 `branch` 读到的第 `i` 个提交。
    pub(crate) fn commit(&self, branch: &str, i: usize) -> Option<&Commit> {
        match self.commits.get(branch) {
            Some((_, Load::Ready(commits))) => commits.get(i),
            _ => None,
        }
    }

    /// 提交 `oid` 改动的第 `i` 个文件。
    pub(crate) fn file(&self, oid: &str, i: usize) -> Option<&CommitFile> {
        match self.files.get(oid) {
            Some(Load::Ready(files)) => files.get(i),
            _ => None,
        }
    }

    pub(crate) fn is_open(&self, branch: &str) -> bool {
        self.open.contains(branch)
    }
}

/// 把改动的文件按所在目录（相对 `root`，几级合在一起写）分组：有目录的按目录名排在前面，
/// 仓库根目录下的文件在最后。每组是（目录，文件下标）；根目录的一组目录为 `None`。
pub(crate) fn file_groups(root: &Path, files: &[CommitFile]) -> Vec<(Option<String>, Vec<usize>)> {
    let mut dirs: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut top = Vec::new();
    for (i, file) in files.iter().enumerate() {
        let dir = (file.path.parent())
            .map(|d| d.strip_prefix(root).unwrap_or(d))
            .map(|d| d.to_string_lossy().replace('\\', "/"))
            .filter(|d| !d.is_empty());
        match dir {
            Some(dir) => dirs.entry(dir).or_default().push(i),
            None => top.push(i),
        }
    }
    let mut groups: Vec<_> = dirs.into_iter().map(|(d, f)| (Some(d), f)).collect();
    if !top.is_empty() {
        groups.push((None, top));
    }
    groups
}

impl App {
    /// 在分支面板的各行 `rows` 里，展开的分支下面插入它的提交，展开的提交下面插入它改动的文件。
    pub(super) fn grow_branch_tree(&self, rows: Vec<BranchRow>) -> Vec<BranchRow> {
        let tree = &self.git.log.branch_tree;
        if tree.open.is_empty() {
            return rows;
        }
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let open = match &row {
                BranchRow::Branch { index, depth, .. } => (self.git.branches.get(*index))
                    .filter(|b| tree.open.contains(&b.name))
                    .map(|b| (b.name.clone(), *depth + 1)),
                _ => None,
            };
            out.push(row);
            if let Some((branch, depth)) = open {
                self.branch_tree_commits(&branch, depth, &mut out);
            }
        }
        out
    }

    fn branch_tree_commits(&self, branch: &str, depth: usize, out: &mut Vec<BranchRow>) {
        let tree = &self.git.log.branch_tree;
        let commits = match tree.commits.get(branch).map(|(_, load)| load) {
            None | Some(Load::Loading) => return out.push(note(t!("git-log-tree-loading"), depth)),
            Some(Load::Failed(e)) => return out.push(note(e, depth)),
            Some(Load::Ready(commits)) => commits,
        };
        if commits.is_empty() {
            return out.push(note(t!("git-log-tree-no-commits"), depth));
        }
        for (i, commit) in commits.iter().enumerate() {
            let key = (branch.to_owned(), commit.oid.clone());
            let open = tree.open_commits.contains(&key);
            out.push(BranchRow::TreeCommit {
                branch: branch.to_owned(),
                commit: i,
                depth,
                open,
            });
            if open {
                self.branch_tree_files(branch, (i, &commit.oid), depth + 1, out);
            }
        }
    }

    fn branch_tree_files(
        &self,
        branch: &str,
        (commit, oid): (usize, &str),
        depth: usize,
        out: &mut Vec<BranchRow>,
    ) {
        let files = match self.git.log.branch_tree.files.get(oid) {
            None | Some(Load::Loading) => return out.push(note(t!("git-log-tree-loading"), depth)),
            Some(Load::Failed(e)) => return out.push(note(e, depth)),
            Some(Load::Ready(files)) => files,
        };
        if files.is_empty() {
            return out.push(note(t!("git-log-tree-no-files"), depth));
        }
        let root = self.git.root.clone().unwrap_or_default();
        for (dir, indices) in file_groups(&root, files) {
            let inner = match dir {
                Some(label) => {
                    out.push(BranchRow::TreeDir { label, depth });
                    depth + 1
                }
                None => depth,
            };
            out.extend(indices.into_iter().map(|file| BranchRow::TreeFile {
                branch: branch.to_owned(),
                commit,
                file,
                depth: inner,
            }));
        }
    }

    /// 展开或收起分支面板第 `i` 行的分支，子行逐渐露出。
    pub(super) fn toggle_log_tree_branch(&mut self, i: usize) {
        let Some(index) = self.log_branch_index(i) else {
            return;
        };
        let before = self.log_branch_rows();
        self.toggle_tree_branch(index);
        self.fold_log_branch_rows(i, before);
    }

    /// 展开或收起分支列表（`GitState::branches`）里第 `index` 个分支；第一次展开、或分支移动过
    /// 以后在后台读它的提交。
    pub(in crate::app) fn toggle_tree_branch(&mut self, index: usize) {
        let Some(branch) = self.git.branches.get(index).cloned() else {
            return;
        };
        let tree = &mut self.git.log.branch_tree;
        if tree.open.remove(&branch.name) {
            return;
        }
        tree.open.insert(branch.name.clone());
        let stale = match tree.commits.get(&branch.name) {
            Some((tip, Load::Ready(_) | Load::Loading)) => *tip != branch.oid,
            _ => true,
        };
        if stale {
            self.load_tree_commits(branch.name, branch.oid);
        }
    }

    /// 展开或收起分支 `branch` 下的第 `commit` 个提交；第一次展开时在后台读它改动的文件。
    fn toggle_tree_commit(&mut self, branch: &str, commit: usize) {
        let tree = &self.git.log.branch_tree;
        let Some(found) = tree.commit(branch, commit).cloned() else {
            return;
        };
        let key = (branch.to_owned(), found.oid.clone());
        let tree = &mut self.git.log.branch_tree;
        if tree.open_commits.remove(&key) {
            return;
        }
        tree.open_commits.insert(key);
        if !matches!(
            tree.files.get(&found.oid),
            Some(Load::Ready(_) | Load::Loading)
        ) {
            self.load_tree_files(found);
        }
    }

    /// 点了分支面板里展开出来的行：提交展开或收起，文件打开它在这个提交里的差异。
    ///
    /// 返回这一行是不是展开出来的行；不是时由调用方按分支面板原来的行处理。
    pub(super) fn press_log_tree_row(&mut self, i: usize, row: &BranchRow) -> bool {
        match row {
            BranchRow::TreeCommit { .. } | BranchRow::TreeFile { .. } => {}
            BranchRow::TreeDir { .. } | BranchRow::TreeNote { .. } => return true,
            _ => return false,
        }
        match row {
            BranchRow::TreeCommit { branch, commit, .. } => {
                let before = self.log_branch_rows();
                self.toggle_tree_commit(branch, *commit);
                self.fold_log_branch_rows(i, before);
            }
            BranchRow::TreeFile {
                branch,
                commit,
                file,
                ..
            } => self.open_tree_file(branch, *commit, *file),
            _ => {}
        }
        true
    }

    /// 点了提交视图分支一组的第 `i` 行（[`App::sidebar_branch_rows`] 的下标）：组、目录收起或
    /// 展开，分支、提交展开或收起，文件打开差异；双击分支签出它。
    pub(in crate::app) fn press_sidebar_branch_row(&mut self, i: usize, double: bool) {
        let Some(row) = self.sidebar_branch_rows().into_iter().nth(i) else {
            return;
        };
        match row {
            BranchRow::Branch { index, .. } if double => {
                let branch = self.git.branches.get(index).filter(|b| !b.current).cloned();
                if let Some(branch) = branch {
                    // 第一下已经展开了，签出时收回去。
                    self.toggle_tree_branch(index);
                    self.run_branch_op(crate::app::git::branch::BranchOp::Checkout, branch);
                }
            }
            BranchRow::Branch { index, .. } => self.toggle_tree_branch(index),
            BranchRow::TreeCommit { branch, commit, .. } => {
                self.toggle_tree_commit(&branch, commit)
            }
            BranchRow::TreeFile {
                branch,
                commit,
                file,
                ..
            } => self.open_tree_file(&branch, commit, file),
            BranchRow::Locals { recent, .. } => self.toggle_branch_folder_key(locals_key(recent)),
            BranchRow::Remotes { .. } => self.toggle_branch_folder_key((true, String::new())),
            BranchRow::Tags { .. } => self.toggle_branch_folder_key((false, String::new())),
            BranchRow::Folder { remote, path, .. } => {
                self.toggle_branch_folder_key((remote, path));
            }
            _ => {}
        }
        self.request_redraw();
    }

    /// 提交视图分支一组里各行的范围（标题行下面）；没有这一组或收起时为 `None`。
    pub(crate) fn sidebar_branch_rows_area(&self) -> Option<Rect> {
        if self.git.commit.branches_folded {
            return None;
        }
        let area = self.commit_parts().branches?;
        let top = area.y + crate::app::DRAWER_TOP + crate::app::git::commit::COMMIT_ROW;
        Some(Rect::new(
            area.x,
            top,
            area.w,
            (area.bottom() - top).max(0.0),
        ))
    }

    /// 提交视图分支一组的最大滚动距离（逻辑像素）。
    pub(crate) fn sidebar_branches_max_scroll(&self) -> f32 {
        let Some(area) = self.sidebar_branch_rows_area() else {
            return 0.0;
        };
        let content = self.sidebar_branch_rows().len() as f32 * BRANCH_ROW + LOG_LIST_PAD;
        (content - area.h).max(0.0)
    }

    fn toggle_branch_folder_key(&mut self, key: (bool, String)) {
        if !self.git.branch_folders.remove(&key) {
            self.git.branch_folders.insert(key);
        }
    }

    /// 打开分支 `branch` 下第 `commit` 个提交改动的第 `file` 个文件的差异，与详情里点文件相同。
    fn open_tree_file(&mut self, branch: &str, commit: usize, file: usize) {
        let Some(root) = self.git.root.clone() else {
            return;
        };
        let tree = &self.git.log.branch_tree;
        let Some(commit) = tree.commit(branch, commit) else {
            return;
        };
        let Some(Load::Ready(files)) = tree.files.get(&commit.oid) else {
            return;
        };
        let source = LogDiffSource {
            root,
            old: commit.parents.first().cloned(),
            new: commit.oid.clone(),
            merge: commit.parents.len() == 2,
            version: short(&commit.oid).to_owned(),
            subject: commit.subject.clone(),
            detail: format!("{} · {}", commit.author, commit.local),
            files: files.clone(),
            spans: Vec::new(),
        };
        self.diff.land = None;
        self.load_log_diff(Arc::new(source), file);
    }

    fn load_tree_commits(&mut self, branch: String, tip: String) {
        let Some(root) = self.git.root.clone() else {
            return;
        };
        (self.git.log.branch_tree.commits).insert(branch.clone(), (tip.clone(), Load::Loading));
        let sender = self.git.log.results.0.clone();
        self.spawn_git(UserEvent::GitLog, move |tool| {
            let cancel = Cancel::default();
            let result = match tool {
                Ok(git) => git.commits_from(&root, &tip, TREE_COMMITS, &cancel),
                Err(e) => Err(unusable(&e)),
            };
            let _ = sender.send(Loaded::TreeCommits {
                branch,
                tip,
                result,
            });
        });
    }

    fn load_tree_files(&mut self, commit: Commit) {
        let Some(root) = self.git.root.clone() else {
            return;
        };
        let oid = commit.oid.clone();
        self.git
            .log
            .branch_tree
            .files
            .insert(oid.clone(), Load::Loading);
        let sender = self.git.log.results.0.clone();
        self.spawn_git(UserEvent::GitLog, move |tool| {
            let cancel = Cancel::default();
            let parent = commit.parents.first().map(String::as_str);
            let result = match tool {
                Ok(git) => git.commit_files(&root, parent, &oid, &cancel),
                Err(e) => Err(unusable(&e)),
            };
            let _ = sender.send(Loaded::TreeFiles { oid, result });
        });
    }

    /// 后台读到了分支 `branch` 从 `tip` 往回的提交；读的时候分支已经移动了就丢掉。
    pub(super) fn tree_commits_arrived(
        &mut self,
        branch: String,
        tip: &str,
        result: Result<Vec<Commit>, String>,
    ) {
        let tree = &mut self.git.log.branch_tree;
        let Some(entry) = tree.commits.get_mut(&branch).filter(|(t, _)| t == tip) else {
            return;
        };
        entry.1 = match result {
            Ok(commits) => Load::Ready(commits),
            Err(e) => Load::Failed(e),
        };
        self.request_redraw();
    }

    pub(super) fn tree_files_arrived(
        &mut self,
        oid: String,
        result: Result<Vec<CommitFile>, String>,
    ) {
        let load = match result {
            Ok(files) => Load::Ready(files),
            Err(e) => Load::Failed(e),
        };
        self.git.log.branch_tree.files.insert(oid, load);
        self.request_redraw();
    }

    /// 分支列表刷新以后：已经不在的分支不再展开，展开着的分支移动过的重读提交。
    pub(in crate::app) fn refresh_log_tree(&mut self) {
        let tree = &mut self.git.log.branch_tree;
        if tree.open.is_empty() && tree.commits.is_empty() {
            return;
        }
        let tips: HashMap<&str, &str> = (self.git.branches.iter())
            .map(|b| (b.name.as_str(), b.oid.as_str()))
            .collect();
        tree.open.retain(|name| tips.contains_key(name.as_str()));
        tree.open_commits
            .retain(|(name, _)| tips.contains_key(name.as_str()));
        tree.commits
            .retain(|name, _| tips.contains_key(name.as_str()));
        let stale: Vec<(String, String)> = (tree.open.iter())
            .filter_map(|name| {
                let tip = tips.get(name.as_str())?;
                let moved = tree.commits.get(name).is_none_or(|(t, _)| t != tip);
                moved.then(|| (name.clone(), (*tip).to_owned()))
            })
            .collect();
        for (name, tip) in stale {
            self.load_tree_commits(name, tip);
        }
    }
}

/// 展开的一层还没有内容时写的一行说明。
fn note(text: &str, depth: usize) -> BranchRow {
    BranchRow::TreeNote {
        text: text.to_owned(),
        depth,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winc_editor::git::Change;

    fn file(path: &str) -> CommitFile {
        CommitFile {
            path: PathBuf::from(path),
            from: None,
            change: Change::Modified,
            lines: Some((1, 0)),
        }
    }

    /// 同一目录的文件归到一组，即使按路径排序时中间夹着子目录里的文件；根目录的文件在最后。
    #[test]
    fn files_group_by_their_directory_with_top_level_files_last() {
        let files = [
            file("/r/README.md"),
            file("/r/domain/a.go"),
            file("/r/domain/pricing/b.go"),
            file("/r/domain/z.go"),
        ];
        let groups = file_groups(Path::new("/r"), &files);
        assert_eq!(
            groups,
            [
                (Some("domain".to_owned()), vec![1, 3]),
                (Some("domain/pricing".to_owned()), vec![2]),
                (None, vec![0]),
            ]
        );
    }
}
