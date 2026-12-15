//! 改动列表的过滤框：改动列表有焦点时按「查找」打开，按相对仓库根目录的路径过滤各仓库的
//! 改动。
//!
//! 与文件树的过滤框相同：文字为空时焦点一离开就关掉；有文字时一直按它过滤，`Esc` 先清空、
//! 再关掉。

use winit::event::KeyEvent;
use winit::keyboard::{Key, NamedKey};

use super::*;

impl App {
    /// 打开过滤框并把焦点放进去，选中其中已有的文字。
    pub(in crate::app) fn open_commit_filter(&mut self) {
        let field = self
            .git
            .commit
            .filter
            .get_or_insert_with(TextField::default);
        field.select_all();
        self.set_focus(Focus::CommitFilter);
        self.request_redraw();
    }

    /// 关掉过滤框，列表恢复原样；焦点在过滤框中时回到列表。
    pub(in crate::app) fn close_commit_filter(&mut self) {
        if self.git.commit.filter.take().is_none() {
            return;
        }
        self.git.commit.set_query("");
        if self.focus == Focus::CommitFilter {
            self.set_focus(Focus::CommitList);
        }
        self.reveal_commit_selection();
        self.request_redraw();
    }

    /// 过滤框中的文字变了：按它重排列表，滚回顶部。
    pub(in crate::app) fn commit_filter_changed(&mut self) {
        let text = self.git.commit.filter.as_ref().map_or("", |f| f.text());
        let text = text.to_owned();
        self.git.commit.set_query(&text);
        self.git.commit.scroll = 0.0;
    }

    /// 过滤框中的按键：`↓`、`Enter` 回到列表（没有选中的文件时选中第一个），`Esc` 先清空文字、
    /// 再关掉过滤框；其余按输入框处理。
    pub(in crate::app) fn on_key_commit_filter(&mut self, event: &KeyEvent, base: &str, cmd: bool) {
        let typed = (self.git.commit.filter.as_ref()).is_some_and(|f| !f.text().is_empty());
        match &event.logical_key {
            Key::Named(NamedKey::Escape) if typed => {
                self.edit_field(|f| {
                    f.set_text("");
                    true
                });
            }
            Key::Named(NamedKey::Escape) => self.close_commit_filter(),
            Key::Named(NamedKey::Enter | NamedKey::ArrowDown) => {
                self.set_focus(Focus::CommitList);
                let shown = self.git.commit.selected.as_deref().is_some_and(|path| {
                    let status = self.git.status.as_ref();
                    let index = status.and_then(|s| s.entries.iter().position(|e| e.path == path));
                    let rows = self.commit_rows();
                    index.is_some_and(|i| rows.file_row(i, None).is_some())
                });
                if !shown {
                    // 列表里没有可见的选中文件：`↓` 从头选第一个。
                    self.git.commit.selected = None;
                    self.git.commit.cursor = None;
                    self.commit_list_key(&Key::Named(NamedKey::Home));
                }
                self.settle_commit_filter();
                self.request_redraw();
            }
            _ => self.on_key_field(event, base, cmd),
        }
    }

    /// 每次按键、按下鼠标之后：焦点已离开文字为空的过滤框时关掉它。
    pub(in crate::app) fn settle_commit_filter(&mut self) {
        let empty = (self.git.commit.filter.as_ref()).is_some_and(|f| f.text().is_empty());
        if empty && self.focus != Focus::CommitFilter {
            self.close_commit_filter();
        }
    }
}
