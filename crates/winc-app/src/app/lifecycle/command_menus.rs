//! macOS 菜单栏中的命令菜单：内容见 [`app_menu`](super::app_menu)，快捷键取当前键位表中的键；
//! 键位、界面语言或模块的开关变化时重建（菜单见 `crate::macos::set_command_menus`）。

use std::cell::{Cell, RefCell};

use winc_i18n::Revision;

use super::app_menu::{MENUS, titles};
use super::*;
use crate::macos::{CommandItem, CommandMenu, CommandMenuKind};
use winc_keymap::{Action, Context, Lookup, Module, Os, Stroke};

/// 各命令菜单的种类，顺序同 [`MENUS`]。
const KINDS: [CommandMenuKind; 5] = [
    CommandMenuKind::Plain,
    CommandMenuKind::Edit,
    CommandMenuKind::Plain,
    // 全屏在「窗口」菜单中（系统的标准项）。
    CommandMenuKind::Plain,
    CommandMenuKind::Help,
];

/// 菜单项编号中菜单的序号所占的倍数：编号为菜单的序号乘以它，加上项的序号。
const TAG_STRIDE: isize = 100;

/// 建菜单时的状态：键位表、界面文字的版本和各模块的开关；与上次相同时不重建。
type Built = (usize, Revision, [bool; 5]);

/// 计算菜单项让出的按键时的状态：键位表、焦点所在的区域、已按下的第一段，和用户为插件目标指定的
/// 可用按键。与上次相同时不重新计算。
type Released = (usize, Context, Option<Stroke>, Vec<Stroke>);

thread_local! {
    /// 上次建菜单时的状态；还没建过时为 `None`。只在主线程上使用。
    static BUILT: Cell<Option<Built>> = const { Cell::new(None) };
    /// 上次计算菜单项让出的按键时的状态，尚未计算时为 `None`。只在主线程上使用。
    static CHORDS: RefCell<Option<Released>> = const { RefCell::new(None) };
}

impl App {
    /// 使菜单栏的命令菜单与当前的键位、界面语言和模块的开关一致，有变化时重建。没有窗口时
    /// （测试中）不建。
    pub(crate) fn sync_command_menus(&self) {
        if self.window.handle.is_none() {
            return;
        }
        let modules = [
            Module::Git,
            Module::Terminal,
            Module::Remote,
            Module::Lsp,
            Module::Debug,
        ]
        .map(|module| self.module_enabled(Some(module)));
        let table = std::sync::Arc::as_ptr(&winc_keymap::current()).cast::<()>() as usize;
        let state = (table, winc_i18n::revision(), modules);
        if BUILT.get() == Some(state) {
            return;
        }
        BUILT.set(Some(state));
        crate::macos::set_command_menus(&self.command_menus());
    }

    /// 让菜单项让出由键位表处理的按键（见 `crate::macos::release_chord_keys`）：未按下第一段时为
    /// 焦点所在区域中各组合键的第一段和用户指定的单段按键，等待第二段时为可与第一段组合的第二段。
    /// 方案自带的单段按键不让出。
    ///
    /// 窗口没有焦点或模态界面打开时按键不经过键位表，菜单项保持原样。状态与上次相同时不做任何
    /// 事。没有窗口时（测试中）不做。
    pub(crate) fn sync_chord_menu_keys(&self) {
        if self.window.handle.is_none() {
            return;
        }
        let modal =
            self.settings.open || self.overlays.has_dialog() || self.overlays.alert.is_some();
        if modal || !self.window.focused {
            Self::clear_chord_menu_keys();
            return;
        }
        let table = winc_keymap::current();
        let context = self.key_context();
        let pending = self.pending_stroke();
        let plugin = self.plugin_user_strokes(pending);
        let state = (
            std::sync::Arc::as_ptr(&table).cast::<()>() as usize,
            context,
            pending,
            plugin.clone(),
        );
        if CHORDS.with_borrow(|last| last.as_ref() == Some(&state)) {
            return;
        }
        CHORDS.set(Some(state));
        let preset = winc_keymap::current_preset().bindings(Os::CURRENT);
        let bound = table.iter().filter_map(|b| match (pending, b.second) {
            (None, Some(_)) => (winc_keymap::lookup(&table, b.first, None, context)
                == Lookup::Chord)
                .then_some(b.first),
            (None, None) => (!preset.contains(b)
                && matches!(
                    winc_keymap::lookup(&table, b.first, None, context),
                    Lookup::Run(run) if run.contains(&b.action)
                ))
            .then_some(b.first),
            (Some(first), Some(second)) => (b.first == first
                && matches!(
                    winc_keymap::lookup(&table, second, pending, context),
                    Lookup::Run(run) if !run.is_empty()
                ))
            .then_some(second),
            (Some(_), None) => None,
        });
        let mut keys: Vec<(String, usize)> = Vec::new();
        for key in bound.chain(plugin).filter_map(crate::macos::key_equivalent) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        crate::macos::release_chord_keys(&keys);
    }

    /// 恢复 [`Self::sync_chord_menu_keys`] 去掉的菜单项快捷键：没有窗口处理按键时，「退出」等
    /// 菜单项仍须处理。
    pub(crate) fn clear_chord_menu_keys() {
        CHORDS.set(None);
        crate::macos::release_chord_keys(&[]);
    }

    /// 返回各命令菜单的内容；关掉的模块的命令和它们留下的多余分隔线不列出。
    pub(in crate::app) fn command_menus(&self) -> Vec<CommandMenu> {
        (KINDS.into_iter().zip(MENUS).zip(titles()).enumerate())
            .map(|(m, ((kind, actions), title))| {
                let tagged = (actions.iter().enumerate())
                    .map(|(i, action)| action.map(|action| (action, i)));
                let mut items: Vec<Option<CommandItem>> = Vec::new();
                for item in tagged {
                    match item {
                        None if items.last().is_some_and(Option::is_some) => items.push(None),
                        None => {}
                        Some((action, i)) if self.module_enabled(action.module()) => {
                            items.push(Some(CommandItem {
                                title: action.title().to_owned(),
                                tag: m as isize * TAG_STRIDE + i as isize,
                                key: menu_key(action),
                            }))
                        }
                        Some(_) => {}
                    }
                }
                if items.last().is_some_and(Option::is_none) {
                    items.pop();
                }
                CommandMenu {
                    title: title.to_owned(),
                    kind,
                    items,
                }
            })
            .collect()
    }

    /// 选中了命令菜单中编号为 `tag` 的项：与按下它的快捷键一样执行对应的命令。
    pub(in crate::app) fn run_command_menu(&mut self, tag: isize) {
        let (menu, item) = (tag / TAG_STRIDE, tag % TAG_STRIDE);
        let action = usize::try_from(menu)
            .ok()
            .and_then(|m| MENUS.get(m))
            .and_then(|actions| actions.get(usize::try_from(item).ok()?).copied()?);
        if let Some(action) = action {
            self.run_menu_action(action);
        }
    }
}

/// 返回命令 `action` 在菜单中显示的快捷键：编辑区或其他位置生效的第一个单段按键；只能用组合键
/// 或鼠标键执行时不显示（菜单项的快捷键只有一段按键）。
fn menu_key(action: Action) -> Option<(String, usize)> {
    let table = winc_keymap::current();
    let shown = |b: &&winc_keymap::Binding| {
        b.action == action
            && b.second.is_none()
            && !b.first.key.is_mouse()
            && (b.when.covers(Context::Editor) || b.when.covers(Context::Other))
    };
    crate::macos::key_equivalent(table.iter().find(shown)?.first)
}
