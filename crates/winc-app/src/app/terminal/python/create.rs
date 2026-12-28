//! 启动目录中有 Python 文件、却没有虚拟环境时，询问是否创建 `.venv`，同意后在后台创建。

use std::path::{Path, PathBuf};

use winc_backend::fs;
use winc_editor::shell::{Cancel, Feed, Kept, Shell, capture_background};

use crate::app::lifecycle::alert::AlertButton;
use crate::app::{App, NoticeKind, UserEvent};

/// 创建的虚拟环境的目录名。
const VENV: &str = ".venv";

/// 目录 `dir` 是否像一个需要虚拟环境的 Python 项目：直接含有 `.py` 文件或 Python 项目文件。
///
/// Poetry 管理的项目（有 `poetry.lock`）把环境放在别处，不算。
pub(super) fn wants_venv(dir: &Path) -> bool {
    if fs::is_file(dir.join("poetry.lock")) && !fs::is_file(dir.join("uv.lock")) {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    (entries.flatten()).any(|entry| {
        let name = entry.name.to_string_lossy();
        entry.kind.is_file()
            && (name.ends_with(".py")
                || ["pyproject.toml", "requirements.txt", "setup.py"].contains(&name.as_ref()))
    })
}

impl App {
    /// 询问是否在目录 `dir` 中创建虚拟环境。
    pub(super) fn ask_create_venv(&mut self, dir: PathBuf) {
        let message = winc_i18n::t!("terminal-python-create-confirm");
        let path = dir.join(VENV).display().to_string();
        let detail = winc_i18n::t!("terminal-python-create-confirm-detail", path = path);
        let buttons = vec![
            AlertButton::new(winc_i18n::t!("terminal-python-create-action")),
            AlertButton::cancel(winc_i18n::t!("terminal-python-create-decline")),
        ];
        let asked = dir.clone();
        let shown = self.show_alert(message, &detail, buttons, None, move |index, _| {
            Some(UserEvent::PythonCreateVenv(asked.clone(), index == 0))
        });
        // 提示框暂时无法弹出（已有别的提示框）时不记录，下一次排版再问。
        if shown {
            self.terminal.python_asking = Some(dir);
        }
    }

    /// 回答了是否在目录 `dir` 中创建虚拟环境：同意时在后台创建，创建完再建等着的标签；拒绝只记到
    /// 本次运行结束。
    pub(crate) fn answered_create_venv(&mut self, dir: PathBuf, create: bool) {
        self.terminal.python_asking = None;
        if !create {
            self.terminal.python_no_venv.push(dir);
            self.relayout();
            self.request_redraw();
            return;
        }
        let path = dir.join(VENV).display().to_string();
        self.flash(winc_i18n::t!("terminal-python-creating", path = path));
        self.terminal.python_creating = Some(dir.clone());
        let shell = self.format.formatter.shell().clone();
        let Some(proxy) = self.link.proxy.clone() else {
            let result = create_venv(&shell, &dir);
            self.created_venv(dir, result);
            return;
        };
        winc_editor::background::spawn_blocking(move || {
            let result = create_venv(&shell, &dir);
            let _ = proxy.send_event(UserEvent::PythonVenvCreated(dir, result));
        });
    }

    /// 目录 `dir` 中的虚拟环境创建完了。用户同意了创建，环境直接加载，不再询问。
    pub(crate) fn created_venv(&mut self, dir: PathBuf, result: Result<PathBuf, String>) {
        self.terminal.python_creating = None;
        match result {
            Ok(venv) => {
                let path = venv.display().to_string();
                self.flash(winc_i18n::t!("terminal-python-created", path = path));
                self.update_state(move |state| state.trust_repo(&venv, 1));
            }
            Err(error) => {
                let message = winc_i18n::t!("terminal-python-create-failed", error = error);
                self.notify(NoticeKind::Error, message);
                self.terminal.python_no_venv.push(dir);
            }
        }
        self.relayout();
        self.request_redraw();
    }
}

/// 在目录 `dir` 中创建 `.venv`：装了 uv 时用 `uv venv`（按项目要求的版本选解释器），否则用系统
/// 解释器的 `venv` 模块。返回环境的目录，失败时返回原因。应在后台线程调用。
fn create_venv(shell: &Shell, dir: &Path) -> Result<PathBuf, String> {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let mut command = if let Some(uv) = shell.find("uv") {
        let mut command = shell.command(&uv);
        command.args(["venv", VENV]);
        command
    } else if let Some(python) = shell.find(python) {
        let mut command = shell.command(&python);
        command.args(["-m", "venv", VENV]);
        command
    } else {
        return Err(winc_i18n::t!("terminal-python-create-no-python").to_owned());
    };
    command.current_dir(dir);
    let output = capture_background(
        &mut command,
        Feed::Once(Vec::new()),
        &Cancel::default(),
        Kept::Nothing,
        |_, _| {},
    );
    match output.failure {
        Some(failure) => Err(failure),
        None => Ok(dir.join(VENV)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 有 `.py` 文件或项目文件的目录要虚拟环境；Poetry 项目和没有 Python 文件的目录不要。
    #[test]
    fn python_projects_want_a_venv() {
        let base = std::env::temp_dir().join(format!("winc-wants-venv-{}", std::process::id()));
        let case = |name: &str, files: &[&str]| {
            let dir = base.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for file in files {
                std::fs::write(dir.join(file), "").unwrap();
            }
            wants_venv(&dir)
        };
        assert!(case("script", &["main.py"]));
        assert!(case("requirements", &["requirements.txt"]));
        assert!(!case("poetry", &["app.py", "poetry.lock"]));
        assert!(!case("other", &["readme.md"]));
        let _ = std::fs::remove_dir_all(&base);
    }
}
