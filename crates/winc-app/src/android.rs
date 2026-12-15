//! Android 上缺少、由这里补上的平台能力。

use winit::event::KeyEvent;
use winit::keyboard::Key;

/// winit 在 Android 上没有 `KeyEventExtModifierSupplement`：系统按键事件不提供去掉修饰键后的
/// 字符，用 `logical_key` 代替。
pub(crate) trait KeyEventExtModifierSupplement {
    fn key_without_modifiers(&self) -> Key;
}

impl KeyEventExtModifierSupplement for KeyEvent {
    fn key_without_modifiers(&self) -> Key {
        self.logical_key.clone()
    }
}

/// 代替 arboard 的进程内剪贴板，接口与 arboard 中用到的部分相同：只在 winc 自己的窗口之间
/// 复制粘贴，与其他应用不通。
pub(crate) mod arboard {
    use std::borrow::Cow;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    /// 剪贴板中没有所要格式的内容。
    #[derive(Debug)]
    pub(crate) struct Error;

    /// RGBA 像素的图片。
    #[derive(Clone)]
    pub(crate) struct ImageData<'a> {
        pub width: usize,
        pub height: usize,
        pub bytes: Cow<'a, [u8]>,
    }

    #[derive(Clone)]
    enum Content {
        Text(String),
        Files(Vec<PathBuf>),
        Image(ImageData<'static>),
    }

    static CONTENT: Mutex<Option<Content>> = Mutex::new(None);

    fn content() -> Option<Content> {
        CONTENT.lock().ok()?.clone()
    }

    fn put(content: Content) -> Result<(), Error> {
        *CONTENT.lock().map_err(|_| Error)? = Some(content);
        Ok(())
    }

    pub(crate) struct Clipboard;

    impl Clipboard {
        pub(crate) fn new() -> Result<Self, Error> {
            Ok(Self)
        }

        pub(crate) fn get_text(&mut self) -> Result<String, Error> {
            match content() {
                Some(Content::Text(text)) => Ok(text),
                _ => Err(Error),
            }
        }

        pub(crate) fn set_text<'a>(&mut self, text: impl Into<Cow<'a, str>>) -> Result<(), Error> {
            put(Content::Text(text.into().into_owned()))
        }

        pub(crate) fn get_image(&mut self) -> Result<ImageData<'static>, Error> {
            match content() {
                Some(Content::Image(image)) => Ok(image),
                _ => Err(Error),
            }
        }

        pub(crate) fn set_image(&mut self, image: ImageData<'_>) -> Result<(), Error> {
            put(Content::Image(ImageData {
                width: image.width,
                height: image.height,
                bytes: Cow::Owned(image.bytes.into_owned()),
            }))
        }

        pub(crate) fn get(&mut self) -> Get {
            Get
        }

        pub(crate) fn set(&mut self) -> Set {
            Set
        }
    }

    pub(crate) struct Get;

    impl Get {
        pub(crate) fn html(self) -> Result<String, Error> {
            Err(Error)
        }

        pub(crate) fn file_list(self) -> Result<Vec<PathBuf>, Error> {
            match content() {
                Some(Content::Files(files)) => Ok(files),
                _ => Err(Error),
            }
        }
    }

    pub(crate) struct Set;

    impl Set {
        pub(crate) fn file_list(self, paths: &[impl AsRef<Path>]) -> Result<(), Error> {
            let files: Vec<PathBuf> = (paths.iter())
                .map(|path| path.as_ref().to_path_buf())
                .filter(|path| path.exists())
                .collect();
            if files.is_empty() {
                return Err(Error);
            }
            put(Content::Files(files))
        }
    }
}

static APP: std::sync::OnceLock<winit::platform::android::activity::AndroidApp> =
    std::sync::OnceLock::new();

/// 记下系统交给 `android_main` 的应用句柄；进程中只有一个。
pub(crate) fn set_app(app: winit::platform::android::activity::AndroidApp) {
    let _ = APP.set(app);
}

/// [`set_app`] 记下的应用句柄。
///
/// # Panics
///
/// 不经 `run_android` 启动、没有记下句柄时。
pub(crate) fn app() -> winit::platform::android::activity::AndroidApp {
    APP.get().expect("run_android 记下了应用句柄").clone()
}

/// 输入法的文字：winit 不转交 GameActivity 的文字事件，由这里读输入法的编辑状态，转成
/// [`winit::event::Ime`]。
///
/// GameActivity 保存一份输入法正在编辑的文字。组字区（`compose_region`）里是组字中的文字，
/// 其余是已经确定的：确定的文字交给 winc 后清空这份文字，下一次输入从空白开始。删除、换行
/// 在文字为空时由输入法作为按键发送，走按键的处理。
pub(crate) mod ime {
    use std::sync::Mutex;

    use winit::event::Ime;
    use winit::platform::android::activity::input::{TextInputState, TextSpan};

    /// 上一次交出的组字文字；没有在组字时为 `None`。
    static PREEDIT: Mutex<Option<String>> = Mutex::new(None);

    /// 读输入法的编辑状态，返回自上次读取以来要交给 winc 的输入法事件。
    pub(crate) fn poll() -> Vec<Ime> {
        let app = super::app();
        let state = app.text_input_state();
        let mut preedit = PREEDIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (events, reset) = step(&state, &mut preedit);
        if let Some(reset) = reset {
            app.set_text_input_state(reset);
        }
        events
    }

    /// 由编辑状态 `state` 和上次交出的组字文字 `preedit` 算出要交出的事件，以及要写回输入法的
    /// 状态（确定的文字交出后去掉）。
    fn step(
        state: &TextInputState,
        preedit: &mut Option<String>,
    ) -> (Vec<Ime>, Option<TextInputState>) {
        let text = &state.text;
        let compose = (state.compose_region)
            .filter(|span| span.start < span.end)
            .map(|span| (byte_at(text, span.start), byte_at(text, span.end)));
        let mut events = Vec::new();
        let (committed, composing) = match compose {
            Some((start, end)) => (
                format!("{}{}", &text[..start], &text[end..]),
                Some(text[start..end].to_owned()),
            ),
            None => (text.clone(), None),
        };
        let mut reset = None;
        if !committed.is_empty() {
            if preedit.take().is_some() {
                events.push(Ime::Preedit(String::new(), None));
            }
            events.push(Ime::Commit(committed));
            // 只留下组字中的文字。
            let left = composing.as_deref().unwrap_or_default();
            let units = left.encode_utf16().count();
            reset = Some(TextInputState {
                text: left.to_owned(),
                selection: TextSpan {
                    start: units,
                    end: units,
                },
                compose_region: (units > 0).then_some(TextSpan {
                    start: 0,
                    end: units,
                }),
            });
        }
        if composing != *preedit {
            match &composing {
                Some(text) => {
                    events.push(Ime::Preedit(text.clone(), Some((text.len(), text.len()))));
                }
                None => events.push(Ime::Preedit(String::new(), None)),
            }
            *preedit = composing;
        }
        (events, reset)
    }

    /// 输入法的位置以 UTF-16 码元计（Java 的字符串），换成 `text` 中的字节位置。
    fn byte_at(text: &str, units: usize) -> usize {
        let mut seen = 0;
        for (at, c) in text.char_indices() {
            if seen >= units {
                return at;
            }
            seen += c.len_utf16();
        }
        text.len()
    }
}

/// 系统的深浅色（设置中的深色模式）。winit 在 Android 上不报告外观，从系统配置读。
pub(crate) fn system_theme() -> winit::window::Theme {
    use winit::platform::android::activity::ndk::configuration::UiModeNight;
    match app().config().ui_mode_night() {
        UiModeNight::Yes => winit::window::Theme::Dark,
        _ => winit::window::Theme::Light,
    }
}

/// 自上次调用以来系统的深浅色变了时返回新的外观；第一次调用只记下当前外观。
///
/// 切换深色模式时系统只发出配置变化，winit 不转成外观变化的事件，由事件循环每次醒来时核对。
pub(crate) fn system_theme_change() -> Option<winit::window::Theme> {
    static LAST: std::sync::Mutex<Option<winit::window::Theme>> = std::sync::Mutex::new(None);
    let theme = system_theme();
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let changed = last.is_some_and(|last| last != theme);
    *last = Some(theme);
    changed.then_some(theme)
}

/// 共享存储的根目录（`/sdcard`）；没有「所有文件访问」权限、读不了时为 `None`。
pub(crate) fn shared_storage() -> Option<std::path::PathBuf> {
    let root = std::path::PathBuf::from("/storage/emulated/0");
    std::fs::read_dir(&root).is_ok().then_some(root)
}

/// 另存为的默认目录：共享存储的 `Documents`，没有时为共享存储的根目录；都读不了时为应用的
/// 私有目录（`HOME`）。
pub(crate) fn documents_dir() -> std::path::PathBuf {
    let home = || std::env::var_os("HOME").map_or_else(|| "/".into(), std::path::PathBuf::from);
    shared_storage().map_or_else(home, |root| {
        let documents = root.join("Documents");
        if documents.is_dir() { documents } else { root }
    })
}
