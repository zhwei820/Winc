//! 在终端中运行单个测试函数：Go 的 `_test.go` 文件中的 `TestXxx`（以及 `Benchmark`、`Fuzz`、
//! `Example`），Rust 文件中带 `#[test]`（或 `#[tokio::test]` 这类 `…::test`）的函数，Blood 文件中的
//! `test "标题"`。行号栏在这些函数的那一行显示运行按钮，点击后按文件拼出只跑这一个测试的命令，交给
//! 运行配置的启动流程。Go 的 `_test.go` 和 Blood 的 `_tests.blood` 还可以在 `package`、`namespace`
//! 那一行的按钮或「运行当前文件」整个运行（见 `script`）。
//!
//! 按行文本识别，不做语法分析：多行的属性、字符串里的 `mod x {` 会认错，认错时测试不会运行（过滤
//! 不到），不会运行别的东西。运行是用户对这个函数明确的操作，与运行脚本一样不再询问。

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Component, Path};
use std::rc::Rc;

use ropey::Rope;
use winc_config::RunConfig;
use winc_editor::{Document, DocumentId};

use super::RunEntry;
use crate::app::App;

/// 测试函数所在文件的语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Go,
    Rust,
    /// `whole`：文件名以 `_tests.blood` 结尾，可以整个运行。其他文件交给 `blood test` 时会连同
    /// 旁边的测试文件和调用方的测试一起运行，只提供单个测试。
    Blood {
        whole: bool,
    },
}

/// 文件中的一个测试函数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TestFn {
    /// 函数名所在的行（从 0 起）。
    pub line: usize,
    /// 函数名；Blood 是还原转义后的标题。
    pub name: String,
    /// Rust：文件内嵌套的 `mod` 路径（如 `tests`），不在 `mod` 中时为空。
    module: String,
    /// Go 的 `BenchmarkXxx`：要用 `-bench` 运行。
    bench: bool,
    /// Rust 带 `#[ignore]`：要加 `--include-ignored` 才会运行。
    ignored: bool,
    /// Go 的 `package` 行、Blood 的 `namespace` 行：运行整个文件，`name` 为空。
    pub file: bool,
}

/// 各文档的测试函数：（计算时文档的版本号，测试函数）；文档内容变化后重新计算。
pub(crate) type TestCache = RefCell<HashMap<DocumentId, (u64, Rc<[TestFn]>)>>;

/// 按文件名判断语言：Go 只认 `_test.go`；Blood 的测试可以写在任何文件中。
fn lang_of(path: &Path) -> Option<Lang> {
    let name = path.file_name()?.to_str()?;
    if name.ends_with("_test.go") {
        Some(Lang::Go)
    } else if name.ends_with(".rs") {
        Some(Lang::Rust)
    } else if name.ends_with(".blood") {
        Some(Lang::Blood {
            whole: name.ends_with("_tests.blood"),
        })
    } else {
        None
    }
}

fn ident_end(s: &str) -> usize {
    s.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(s.len())
}

/// Go：行首是 `func TestXxx(`（`Benchmark`、`Fuzz`、`Example` 同理）时返回（函数名，是否是基准测试）。
/// `Test` 之后紧跟小写字母的不是测试（`Testify`），与 `go test` 的规则相同。
fn go_test(line: &str) -> Option<(&str, bool)> {
    let rest = line.strip_prefix("func ")?;
    let end = ident_end(rest);
    let (name, after) = rest.split_at(end);
    if !after.starts_with('(') {
        return None;
    }
    let prefix = ["Test", "Benchmark", "Fuzz", "Example"]
        .into_iter()
        .find(|prefix| name.starts_with(prefix))?;
    let tail = &name[prefix.len()..];
    if prefix != "Example" && tail.starts_with(|c: char| c.is_ascii_lowercase()) {
        return None;
    }
    Some((name, prefix == "Benchmark"))
}

/// Rust：`#[test]`、`#[tokio::test]`、`#[tokio::test(flavor = …)]` 这类属性。
fn is_test_attr(attr: &str) -> bool {
    let Some(inner) = attr.strip_prefix("#[") else {
        return false;
    };
    let path = &inner[..inner.find(['(', ']']).unwrap_or(inner.len())];
    path == "test" || path.ends_with("::test")
}

/// Rust：去掉可见性和 `async`、`unsafe` 等修饰后是 `fn name` 时返回函数名。
fn rust_fn_name(line: &str) -> Option<&str> {
    let mut rest = line;
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("pub") {
            rest = match after.trim_start().strip_prefix('(') {
                Some(scoped) => &scoped[scoped.find(')')? + 1..],
                None => after,
            };
            continue;
        }
        let word = &rest[..ident_end(rest)];
        match word {
            "async" | "unsafe" | "const" | "extern" => rest = &rest[word.len()..],
            "fn" => {
                let rest = rest[2..].trim_start();
                let name = &rest[..ident_end(rest)];
                return (!name.is_empty()).then_some(name);
            }
            _ => return None,
        }
    }
}

/// Rust：`mod name {` 时返回模块名。
fn rust_mod_open(line: &str) -> Option<&str> {
    let line = line.strip_suffix('{')?.trim_end();
    let line = match line.strip_prefix("pub") {
        Some(after) => match after.trim_start().strip_prefix('(') {
            Some(scoped) => &scoped[scoped.find(')')? + 1..],
            None => after,
        },
        None => line,
    };
    let name = line.trim_start().strip_prefix("mod ")?.trim();
    (!name.is_empty() && ident_end(name) == name.len()).then_some(name)
}

/// Blood：行首是 `test "标题"` 或 `test r"标题"`（可带 `#`）时返回标题，与 `blood test -k` 匹配的
/// 文字相同：还原转义，`$$` 是一个 `$`，`${…}` 不求值。转义写错时为 `None`。
fn blood_test(line: &str) -> Option<String> {
    let rest = line.strip_prefix("test ")?.trim_start();
    let (title, after) = if let Some(raw) = rest.strip_prefix('r') {
        let body = raw.trim_start_matches('#');
        let close = format!("\"{}", &raw[..raw.len() - body.len()]);
        let (title, after) = body.strip_prefix('"')?.split_once(&close)?;
        (title.to_owned(), after)
    } else {
        blood_string(rest.strip_prefix('"')?)?
    };
    let ends = after.is_empty() || after.starts_with([' ', '\t', '(', '{']);
    (ends && !title.is_empty()).then_some(title)
}

/// Blood：`text` 从字符串左引号之后开始，返回（还原转义后的内容，右引号之后的文字）。
fn blood_string(text: &str) -> Option<(String, &str)> {
    let mut value = String::new();
    let mut chars = text.chars();
    loop {
        match chars.next()? {
            '"' => return Some((value, chars.as_str())),
            '$' => {
                if let Some(rest) = chars.as_str().strip_prefix('$') {
                    chars = rest.chars();
                }
                value.push('$');
            }
            '\\' => value.push(match chars.next()? {
                c @ ('"' | '\'' | '\\') => c,
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '0' => '\0',
                'x' => {
                    let code = chars.next()?.to_digit(16)? * 16 + chars.next()?.to_digit(16)?;
                    char::from_u32(code).filter(char::is_ascii)?
                }
                'u' => {
                    let (code, rest) = chars.as_str().strip_prefix('{')?.split_once('}')?;
                    chars = rest.chars();
                    char::from_u32(u32::from_str_radix(code, 16).ok()?)?
                }
                _ => return None,
            }),
            c => value.push(c),
        }
    }
}

/// 文件中有测试时，在 `head` 行（Go 的 `package`、Blood 的 `namespace`）加一项运行整个文件。
fn add_file_entry(found: &mut Vec<TestFn>, head: Option<usize>) {
    let Some(line) = head.filter(|_| !found.is_empty()) else {
        return;
    };
    let at = found.partition_point(|t| t.line < line);
    found.insert(
        at,
        TestFn {
            line,
            name: String::new(),
            module: String::new(),
            bench: false,
            ignored: false,
            file: true,
        },
    );
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// 返回 `text` 中的测试函数，按行号从小到大。
fn find_tests(lang: Lang, text: &Rope) -> Vec<TestFn> {
    let mut found = Vec::new();
    // Rust：外层的 `mod`（缩进，名字）；按 rustfmt 的缩进找到对应的 `}`。
    let mut mods: Vec<(usize, String)> = Vec::new();
    // Rust：紧挨着的上面几行属性中有没有测试属性、`#[ignore]`。
    let (mut is_test, mut ignored) = (false, false);
    // Go 的 `package`、Blood 的 `namespace` 所在的行。
    let mut head = None;
    for (index, line) in text.lines().enumerate() {
        let line = line.to_string();
        let line = line.trim_end();
        match lang {
            Lang::Go => {
                if head.is_none() && line.starts_with("package ") {
                    head = Some(index);
                }
                if let Some((name, bench)) = go_test(line) {
                    found.push(TestFn {
                        line: index,
                        name: name.to_owned(),
                        module: String::new(),
                        bench,
                        ignored: false,
                        file: false,
                    });
                }
            }
            Lang::Blood { whole } => {
                if whole && head.is_none() && line.starts_with("namespace ") {
                    head = Some(index);
                }
                if let Some(name) = blood_test(line) {
                    found.push(TestFn {
                        line: index,
                        name,
                        module: String::new(),
                        bench: false,
                        ignored: false,
                        file: false,
                    });
                }
            }
            Lang::Rust => {
                let trimmed = line.trim_start();
                if trimmed.is_empty() || trimmed.starts_with("//") {
                    continue;
                }
                let indent = indent_of(line);
                while trimmed.starts_with('}') && mods.last().is_some_and(|m| m.0 >= indent) {
                    mods.pop();
                }
                if trimmed.starts_with("#[") {
                    is_test |= is_test_attr(trimmed);
                    ignored |= trimmed.starts_with("#[ignore");
                    continue;
                }
                if let Some(name) = rust_mod_open(trimmed) {
                    mods.push((indent, name.to_owned()));
                }
                let attrs = (std::mem::take(&mut is_test), std::mem::take(&mut ignored));
                if let (true, ignored) = attrs
                    && let Some(name) = rust_fn_name(trimmed)
                {
                    let module = mods.iter().map(|m| m.1.as_str());
                    found.push(TestFn {
                        line: index,
                        name: name.to_owned(),
                        module: module.collect::<Vec<_>>().join("::"),
                        bench: false,
                        ignored,
                        file: false,
                    });
                }
            }
        }
    }
    add_file_entry(&mut found, head);
    found
}

/// 工作目录 `dir` 在所属目录 `folder` 中时写成相对路径，与运行脚本相同。
fn cwd_in(dir: &Path, folder: &Path) -> Option<String> {
    match dir.strip_prefix(folder) {
        Ok(inside) if inside.as_os_str().is_empty() => None,
        Ok(inside) => Some(inside.to_string_lossy().into_owned()),
        Err(_) => Some(dir.to_string_lossy().into_owned()),
    }
}

/// Go：在测试文件所在的包目录中运行 `go test`，只跑 `tests` 这几个函数；`-count=1` 不用缓存的
/// 结果。`go test` 不能按文件挑选测试，跑整个文件时按函数名列出。没有测试时为 `None`。
fn go_config(tests: &[TestFn], name: String, path: &Path, folder: &Path) -> Option<RunConfig> {
    let pattern = |bench: bool| {
        let names: Vec<&str> = (tests.iter().filter(|t| !t.file && t.bench == bench))
            .map(|t| t.name.as_str())
            .collect();
        match names.as_slice() {
            [] => None,
            [one] => Some(format!("^{one}$")),
            _ => Some(format!("^({})$", names.join("|"))),
        }
    };
    let (run, bench) = (pattern(false), pattern(true));
    if run.is_none() && bench.is_none() {
        return None;
    }
    let mut args = vec!["-run".into(), run.unwrap_or_else(|| "^$".into())];
    if let Some(bench) = bench {
        args.extend(["-bench".into(), bench]);
    }
    args.push(".".into());
    Some(RunConfig {
        name,
        command: "go test -v -count=1".into(),
        args,
        cwd: cwd_in(path.parent()?, folder),
        env: Vec::new(),
        depends_on: Vec::new(),
        depends_order: Default::default(),
    })
}

/// Blood：在文件所在的目录中运行 `blood test`，由它向上找到包；`test` 为 `None` 时运行整个文件。
/// 标题写成 `-k=标题`，以 `-` 开头时才不会被当作选项。
fn blood_config(test: Option<&TestFn>, path: &Path, folder: &Path) -> Option<RunConfig> {
    let file = path.file_name()?.to_string_lossy().into_owned();
    let mut args = vec![file.clone()];
    if let Some(test) = test {
        args.extend([format!("-k={}", test.name), "--exact".into()]);
    }
    Some(RunConfig {
        name: test.map_or(file, |test| test.name.clone()),
        command: "blood test".into(),
        args,
        cwd: cwd_in(path.parent()?, folder),
        ..RunConfig::default()
    })
}

/// 运行测试文件 `path` 中全部测试 `tests` 的配置；没有测试或这种文件不能整个运行时为 `None`。
fn file_config(tests: &[TestFn], path: &Path, folder: &Path) -> Option<RunConfig> {
    match lang_of(path)? {
        Lang::Go => {
            let name = path.file_name()?.to_string_lossy().into_owned();
            go_config(tests, name, path, folder)
        }
        Lang::Blood { whole: true } if !tests.is_empty() => blood_config(None, path, folder),
        _ => None,
    }
}

/// 文件 `path` 是不是可以整个运行的测试文件：Go 的 `_test.go`、Blood 的 `_tests.blood`。
pub(super) fn is_test_file(path: &Path) -> bool {
    matches!(lang_of(path), Some(Lang::Go | Lang::Blood { whole: true }))
}

/// Rust：从文件向上找到声明了 `[package]` 的 `Cargo.toml`，返回包的目录（跳过只有
/// `[workspace]` 的根清单）。
fn package_dir(path: &Path) -> Option<&Path> {
    path.ancestors().skip(1).find(|dir| {
        let manifest = winc_backend::fs::read_to_string(dir.join("Cargo.toml"));
        manifest.is_ok_and(|text| text.lines().any(|l| l.trim() == "[package]"))
    })
}

/// Rust：文件 `rel`（相对于包目录）属于哪个编译目标、在目标中的模块路径；`has_lib` 表示包中
/// 有 `src/lib.rs`。返回（`cargo test` 选目标的参数，模块路径）；`benches/`、`examples/` 等
/// 不支持时为 `None`。
fn rust_target(rel: &Path, has_lib: bool) -> Option<(Vec<String>, Vec<String>)> {
    let parts: Vec<&str> = rel
        .components()
        .map(|c| match c {
            Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let stem = |part: &str| part.strip_suffix(".rs").unwrap_or(part).to_owned();
    // 目录下的模块路径：去掉 `.rs`，`mod.rs` 和目标的入口文件不算一层。
    let modules = |rest: &[&str], root: &[&str]| -> Vec<String> {
        let mut path: Vec<String> = rest.iter().map(|p| stem(p)).collect();
        if path.last().is_some_and(|last| last == "mod")
            || (rest.len() == 1 && root.contains(&rest[0]))
        {
            path.pop();
        }
        path
    };
    match parts.as_slice() {
        ["src", "bin", file] => Some((vec!["--bin".into(), stem(file)], Vec::new())),
        ["src", "bin", bin, rest @ ..] => Some((
            vec!["--bin".into(), (*bin).to_owned()],
            modules(rest, &["main.rs"]),
        )),
        ["src", "main.rs"] if has_lib => None,
        ["src", rest @ ..] if has_lib => Some((vec!["--lib".into()], modules(rest, &["lib.rs"]))),
        // 只有 `main.rs` 的包：只有一个二进制目标，不用指定。
        ["src", rest @ ..] => Some((Vec::new(), modules(rest, &["main.rs"]))),
        ["tests", file] => Some((vec!["--test".into(), stem(file)], Vec::new())),
        ["tests", dir, rest @ ..] => Some((
            vec!["--test".into(), (*dir).to_owned()],
            modules(rest, &["main.rs"]),
        )),
        _ => None,
    }
}

/// Rust：在包目录中运行 `cargo test`，按完整路径精确匹配这一个测试。
fn rust_config(test: &TestFn, path: &Path, folder: &Path) -> Option<RunConfig> {
    let package = package_dir(path)?;
    let has_lib = winc_backend::fs::is_file(package.join("src").join("lib.rs"));
    let (mut args, mut filter) = rust_target(path.strip_prefix(package).ok()?, has_lib)?;
    filter.extend(
        test.module
            .split("::")
            .filter(|m| !m.is_empty())
            .map(str::to_owned),
    );
    filter.push(test.name.clone());
    args.extend([
        "--".into(),
        filter.join("::"),
        "--exact".into(),
        "--nocapture".into(),
    ]);
    if test.ignored {
        args.push("--include-ignored".into());
    }
    Some(RunConfig {
        name: test.name.clone(),
        command: "cargo test".into(),
        args,
        cwd: cwd_in(package, folder),
        env: Vec::new(),
        depends_on: Vec::new(),
        depends_order: Default::default(),
    })
}

impl App {
    /// 文档 `doc` 中可以运行的测试函数；不是测试文件、终端关着或文件在远端主机上时为 `None`。
    ///
    /// 按文档的版本号缓存：内容不变时不重新识别，可以在每帧的绘制中调用。
    pub(crate) fn test_fns(&self, doc: &Document) -> Option<Rc<[TestFn]>> {
        let path = doc.path.as_deref()?;
        let lang = lang_of(path)?;
        let root = self.editor.root()?;
        if !self.terminal_enabled()
            || winc_backend::is_remote(path)
            || winc_backend::is_remote(root)
        {
            return None;
        }
        let mut cache = self.run.tests.borrow_mut();
        if let Some((revision, found)) = cache.get(&doc.id)
            && *revision == doc.revision
        {
            return Some(Rc::clone(found));
        }
        let found: Rc<[TestFn]> = find_tests(lang, doc.text().rope()?).into();
        cache.retain(|id, _| self.editor.document(*id).is_some());
        cache.insert(doc.id, (doc.revision, Rc::clone(&found)));
        Some(found)
    }

    /// 当前文档第 `line` 行按钮的提示：（测试函数名或运行整个文件时的文件名，是否运行整个文件）。
    pub(crate) fn test_name_at(&self, line: usize) -> Option<(String, bool)> {
        let doc = self.editor.active()?;
        let tests = self.test_fns(doc)?;
        let test = tests.iter().find(|t| t.line == line)?;
        if test.file {
            let name = doc.path.as_deref()?.file_name()?.to_string_lossy();
            return Some((name.into_owned(), true));
        }
        Some((test.name.clone(), false))
    }

    /// 在终端中运行当前文档第 `line` 行的测试函数：文件有未保存的修改时先保存，保存不了就不运行。
    pub(in crate::app) fn run_test_at(&mut self, line: usize) {
        let Some(doc) = self.editor.active() else {
            return;
        };
        let (Some(path), Some(tests)) = (doc.path.clone(), self.test_fns(doc)) else {
            return;
        };
        let Some(test) = tests.iter().find(|t| t.line == line) else {
            return;
        };
        let Some(root) = self.editor.root() else {
            return;
        };
        let ws = self.editor.workspace.as_ref();
        let folder = ws.and_then(|ws| ws.folder_of(&path)).unwrap_or(root);
        let config = match lang_of(&path) {
            _ if test.file => file_config(&tests, &path, folder),
            Some(Lang::Go) => {
                go_config(std::slice::from_ref(test), test.name.clone(), &path, folder)
            }
            Some(Lang::Rust) => rust_config(test, &path, folder),
            Some(Lang::Blood { .. }) => blood_config(Some(test), &path, folder),
            None => None,
        };
        let Some(config) = config else {
            let name = winc_editor::display_name(&path).into_owned();
            self.flash(winc_i18n::t!("terminal-run-file-unsupported", name = name));
            return;
        };
        let entry = RunEntry {
            folder: folder.to_path_buf(),
            config,
            plugin: None,
            detected: false,
            install: None,
            debug: false,
            code: false,
        };
        let (id, dirty) = (doc.id, doc.is_dirty());
        if dirty && !self.write_document(id, None, true) {
            return;
        }
        self.start_run(entry);
    }
}

impl App {
    /// 在终端中运行测试文件 `path`（见 [`is_test_file`]）中全部测试的配置：文件开着时按标签的内容找测试，否则读
    /// 磁盘上的文件。终端关着、文件在远端主机上或文件中没有测试时为 `None`。
    pub(super) fn test_file_run(&self, path: &Path) -> Option<RunEntry> {
        let root = self.editor.root()?;
        if !self.terminal_enabled()
            || winc_backend::is_remote(path)
            || winc_backend::is_remote(root)
        {
            return None;
        }
        let file = self.editor.document_path(path);
        let mut docs = self.editor.documents.iter();
        let tests: Rc<[TestFn]> = match docs.find(|doc| doc.path.as_deref() == Some(&*file)) {
            Some(doc) => self.test_fns(doc)?,
            None => {
                let text = winc_backend::fs::read_to_string(path).ok()?;
                find_tests(lang_of(path)?, &Rope::from_str(&text)).into()
            }
        };
        let ws = self.editor.workspace.as_ref();
        let folder = ws.and_then(|ws| ws.folder_of(path)).unwrap_or(root);
        Some(RunEntry {
            folder: folder.to_path_buf(),
            config: file_config(&tests, path, folder)?,
            plugin: None,
            detected: false,
            install: None,
            debug: false,
            code: false,
        })
    }
}

/// 测试用：识别文本 `text` 中的测试函数，不含运行整个文件的那一项。
#[cfg(test)]
pub(super) fn tests_in(file: &str, text: &str) -> Vec<(usize, String, String, bool, bool)> {
    let lang = lang_of(Path::new(file)).expect("测试文件");
    let found = find_tests(lang, &Rope::from_str(text));
    let found = found.into_iter().filter(|t| !t.file);
    found
        .map(|t| (t.line, t.name, t.module, t.bench, t.ignored))
        .collect()
}

/// 测试用：文件 `file` 中运行整个文件那一项所在的行。
#[cfg(test)]
pub(super) fn file_entry_line(file: &str, text: &str) -> Option<usize> {
    let found = find_tests(lang_of(Path::new(file))?, &Rope::from_str(text));
    let file = found.iter().position(|t| t.file)?;
    assert_eq!(found.iter().filter(|t| t.file).count(), 1);
    Some(found[file].line)
}

/// 测试用：Go 文件中第一个测试的运行配置。
#[cfg(test)]
pub(super) fn go_test_config(text: &str, path: &Path, folder: &Path) -> Option<RunConfig> {
    let test = find_tests(Lang::Go, &Rope::from_str(text))
        .into_iter()
        .find(|t| !t.file)?;
    go_config(std::slice::from_ref(&test), test.name.clone(), path, folder)
}

/// 测试用：运行文件中全部测试的配置。
#[cfg(test)]
pub(super) fn file_test_config(text: &str, path: &Path, folder: &Path) -> Option<RunConfig> {
    file_config(
        &find_tests(lang_of(path)?, &Rope::from_str(text)),
        path,
        folder,
    )
}

/// 测试用：Blood 文件中第一个测试的运行配置。
#[cfg(test)]
pub(super) fn blood_test_config(text: &str, path: &Path, folder: &Path) -> Option<RunConfig> {
    let tests = find_tests(lang_of(path)?, &Rope::from_str(text));
    blood_config(tests.iter().find(|t| !t.file), path, folder)
}

/// 测试用：见 [`rust_target`]。
#[cfg(test)]
pub(super) fn rust_target_of(rel: &str, has_lib: bool) -> Option<(Vec<String>, Vec<String>)> {
    rust_target(Path::new(rel), has_lib)
}

/// 测试用：Rust 文件中第一个测试的运行配置。
#[cfg(test)]
pub(super) fn rust_test_config(text: &str, path: &Path, folder: &Path) -> Option<RunConfig> {
    let test = find_tests(Lang::Rust, &Rope::from_str(text))
        .into_iter()
        .next()?;
    rust_config(&test, path, folder)
}
