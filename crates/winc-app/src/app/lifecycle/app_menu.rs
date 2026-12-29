//! 命令菜单的内容：常用命令按「文件」「编辑」「查找」「视图」「帮助」排列。macOS 上放进系统的
//! 菜单栏（见 `command_menus`）；没有系统菜单栏的平台上由顶栏左端的菜单按钮弹出（见
//! [`App::app_menu_entries`]）。完整的命令列表仍在命令面板中。

use winc_i18n::t;

use super::*;
use crate::app::input::context_menu::{MenuCommand, MenuEntry};
use winc_keymap::Action;

/// 是否在顶栏左端画菜单按钮：Windows 和 Linux 没有系统菜单栏，命令菜单只能从这里打开。
pub(crate) const IN_WINDOW: bool = cfg!(any(windows, target_os = "linux"));

/// 各命令菜单中的命令，顺序同 [`titles`]，`None` 是分隔线；关掉的模块的命令不列出。
pub(in crate::app) const MENUS: [&[Option<Action>]; 5] = {
    use Action::*;
    [
        &[
            Some(NewFile),
            Some(NewWindow),
            None,
            Some(OpenFile),
            Some(OpenFolder),
            Some(OpenRecent),
            None,
            Some(Save),
            Some(SaveAs),
            Some(SaveAll),
            None,
            Some(CloseTab),
            Some(CloseFolder),
            Some(CloseWindow),
        ],
        &[
            Some(Undo),
            Some(Redo),
            None,
            Some(Cut),
            Some(Copy),
            Some(Paste),
            Some(SelectAll),
            None,
            Some(ToggleComment),
            Some(ToggleBlockComment),
            Some(Format),
        ],
        &[
            Some(Find),
            Some(Replace),
            Some(FindNext),
            Some(FindPrevious),
            None,
            Some(FindInFiles),
            Some(ReplaceInFiles),
            None,
            Some(QuickOpen),
            Some(GoToLine),
            Some(GoToSymbol),
            Some(GoToDefinition),
            Some(GoToDefinitionBeside),
        ],
        &[
            Some(ShowCommands),
            None,
            Some(ToggleSidebar),
            Some(ShowFiles),
            Some(ShowOpenEditors),
            Some(ShowOutline),
            Some(ToggleTerminal),
            Some(ShowDebugPanel),
            Some(GitShowLog),
            None,
            Some(SplitRight),
            Some(SplitDown),
            None,
            Some(ToggleWordWrap),
            Some(ToggleMinimap),
            None,
            Some(ZoomIn),
            Some(ZoomOut),
            Some(ResetZoom),
        ],
        &[Some(KeyboardShortcuts), Some(ReleaseNotes)],
    ]
};

/// 在 [`MENUS`] 各菜单末尾追加、只在窗口内的菜单中列出的命令：macOS 上它们在系统的应用菜单和
/// 「窗口」菜单里。
const IN_WINDOW_EXTRA: [&[Option<Action>]; 5] = {
    use Action::*;
    [
        &[None, Some(Settings), None, Some(Quit)],
        &[],
        &[],
        &[None, Some(ToggleFullScreen)],
        &[],
    ]
};

/// 各命令菜单的标题，顺序同 [`MENUS`]。
pub(in crate::app) fn titles() -> [&'static str; 5] {
    [
        t!("menu-file"),
        t!("menu-edit"),
        t!("menu-find"),
        t!("menu-view"),
        t!("menu-help"),
    ]
}

/// 去掉 `actions` 中关掉的模块的命令，以及因此留在开头、末尾或连在一起的分隔线。
pub(in crate::app) fn visible(
    actions: impl IntoIterator<Item = Option<Action>>,
    enabled: impl Fn(Action) -> bool,
) -> Vec<Option<Action>> {
    let mut items: Vec<Option<Action>> = Vec::new();
    for action in actions {
        match action {
            None if items.last().is_some_and(Option::is_some) => items.push(None),
            None => {}
            Some(action) if enabled(action) => items.push(Some(action)),
            Some(_) => {}
        }
    }
    if items.last().is_some_and(Option::is_none) {
        items.pop();
    }
    items
}

impl App {
    /// 顶栏菜单按钮弹出的菜单：每个命令菜单一个子菜单，选中的项与按下它的快捷键一样执行。
    pub(in crate::app) fn app_menu_entries(&self) -> Vec<MenuEntry> {
        (MENUS.iter().zip(IN_WINDOW_EXTRA).zip(titles()))
            .map(|((actions, extra), title)| {
                let all = actions.iter().chain(extra).copied();
                let items = visible(all, |action| self.module_enabled(action.module()))
                    .into_iter()
                    .map(|action| match action {
                        Some(action) => MenuEntry::Item(MenuCommand::AppAction(action), true),
                        None => MenuEntry::Separator,
                    })
                    .collect();
                MenuEntry::Submenu(title.to_owned(), items)
            })
            .collect()
    }

    /// 执行命令菜单中的命令 `action`，与按下它的快捷键一样。设置、对话框、提示框是模态的：
    /// 命令不作用于它们下方的内容，只有查看快捷键和更新日志例外。
    pub(in crate::app) fn run_menu_action(&mut self, action: Action) {
        let modal =
            self.settings.open || self.overlays.has_dialog() || self.overlays.alert.is_some();
        if modal && !matches!(action, Action::KeyboardShortcuts | Action::ReleaseNotes) {
            // 插件对话框的输入框持有焦点时，编辑命令仍作用于该输入框。
            if self.focus == Focus::PluginInput && self.overlays.alert.is_none() {
                self.run_field_action(action);
                self.request_redraw();
            }
            return;
        }
        self.run_action(self.keyboard_action(action));
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 关掉的命令不列出，留下的分隔线不在开头、末尾，也不连在一起。
    #[test]
    fn hidden_commands_leave_no_stray_separators() {
        use Action::*;
        let actions = [
            None,
            Some(Save),
            None,
            Some(GitShowLog),
            None,
            Some(Quit),
            None,
        ];
        let items = visible(actions, |action| action != GitShowLog);
        assert_eq!(items, [Some(Save), None, Some(Quit)]);
    }
}
