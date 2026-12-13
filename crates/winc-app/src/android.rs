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
