//! `run` 的测试：覆盖 shell 的判断、引号规则和启动参数。

use super::*;

fn config() -> RunConfig {
    RunConfig {
        name: "api".into(),
        command: "cargo run".into(),
        args: vec!["--release".into(), "a b".into(), "it's".into()],
        cwd: Some("crates/api".into()),
        env: vec![("RUST_LOG".into(), "debug info".into())],
        ..RunConfig::default()
    }
}

fn texts(args: &[Vec<u8>]) -> Vec<String> {
    let args = args.iter().map(|arg| String::from_utf8_lossy(arg));
    args.map(|arg| arg.into_owned()).collect()
}

/// 文件名、选区和输入中的特殊字符不能结束引号或改变参数的个数。
#[test]
fn hostile_arguments_stay_one_argument_in_each_shell() {
    let powershell = |arg| quote(arg, ShellKind::PowerShell);
    assert_eq!(powershell("notes’$(calc)’.md"), "'notes’’$(calc)’’.md'");
    assert_eq!(powershell("‘$(calc)‛"), "'‘‘$(calc)‛‛'");
    for word in ["a,--output=x.md", "@name", "--%", "-x"] {
        assert_eq!(powershell(word), format!("'{word}'"));
    }
    let cmd = |arg| quote(arg, ShellKind::Cmd);
    assert_eq!(cmd(r"C:\"), r#""C:\\""#);
    assert_eq!(cmd(r"C:\out dir\"), r#""C:\out dir\\""#);
    assert_eq!(cmd(r#"a\"b"#), r#""a\\""b""#);
    assert_eq!(cmd(r"a\b"), r#""a\b""#);
    for kind in [ShellKind::Posix, ShellKind::Wsl, ShellKind::Fish] {
        assert_eq!(quote("=foo.txt", kind), "'=foo.txt'");
    }
    assert_eq!(quote(r"\'(id)#.md", ShellKind::Fish), r"'\\\'(id)#.md'");
}

/// WSL 中插件的命令行经环境变量交给 `/bin/sh`，登录 shell 只解释固定的一行。后台运行时命令行
/// 守着标准输入，本机一端不在时结束。
#[test]
fn wsl_plugin_lines_reach_the_login_shell_only_through_the_environment() {
    let hostile = RunConfig {
        command: "tool".into(),
        args: vec![r"\'(id)#.md".into()],
        cwd: None,
        env: vec![("A".into(), "1".into())],
        ..config()
    };
    let root = Path::new(r"\\wsl.localhost\Ubuntu\home\me\project");
    let (launch, _) = run_launch_mode(&hostile, root, None, true, Vec::new(), false, Some(&[]));
    let args = texts(&launch.args);
    let tool = format!("tool {}", quote(r"\'(id)#.md", ShellKind::Posix));
    let line = format!("{}={}", plugin::RUN_LINE, plugin::watched_line(&tool));
    assert_eq!(args[args.len() - 3..], [plugin::LOGIN_RUN, "A=1", &line]);
}

/// 名字写成绝对路径、上级目录的配置，许可的键仍在配置文件的路径下面，不会是别的目录的键。
#[test]
fn approval_keys_stay_below_the_run_configs_file() {
    let root = Path::new(if cfg!(windows) { "C:\\work" } else { "/work" });
    let file = run_configs_path(root);
    assert_eq!(trust_key(root, &config()), file.join("api"));
    for name in ["/work", "/", "C:\\work", "../../.."] {
        let key = trust_key(
            root,
            &RunConfig {
                name: name.into(),
                ..config()
            },
        );
        assert!(key.starts_with(&file), "{name}: {}", key.display());
        assert_ne!(key, root);
    }
}

/// Go：只认行首的 `TestXxx`、`BenchmarkXxx`、`FuzzXxx`、`ExampleXxx`；方法、`Testify` 这类名字不是测试。
#[test]
fn go_test_functions_are_found_by_go_test_rules() {
    let text = "package app\n\
        func TestSelects(t *testing.T) {}\n\
        func Testify(t *testing.T) {}\n\
        func (s *Suite) TestMethod(t *testing.T) {}\n\
        func Test(t *testing.T) {}\n\
        func BenchmarkSum(b *testing.B) {}\n\
        func FuzzParse(f *testing.F) {}\n\
        func Example_suffix() {}\n\
        func helper() {}\n";
    let names: Vec<_> = (test_fn::tests_in("a_test.go", text).into_iter())
        .map(|(line, name, _, bench, _)| (line, name, bench))
        .collect();
    assert_eq!(
        names,
        [
            (1, "TestSelects".into(), false),
            (4, "Test".into(), false),
            (5, "BenchmarkSum".into(), true),
            (6, "FuzzParse".into(), false),
            (7, "Example_suffix".into(), false),
        ]
    );
}

/// Go：在包目录中只跑这一个函数，基准测试用 `-bench` 且不跑普通测试。
#[test]
fn go_test_runs_one_function_in_its_package() {
    let folder = Path::new("/repo");
    let path = Path::new("/repo/application/renew_test.go");
    let config = test_fn::go_test_config("func TestA(t *testing.T) {}\n", path, folder).unwrap();
    assert_eq!(config.command, "go test -v -count=1");
    assert_eq!(config.args, ["-run", "^TestA$", "."]);
    assert_eq!(config.cwd.as_deref(), Some("application"));
    let bench = test_fn::go_test_config("func BenchmarkA(b *testing.B) {}\n", path, folder);
    assert_eq!(
        bench.unwrap().args,
        ["-run", "^$", "-bench", "^BenchmarkA$", "."]
    );
}

/// Go：整个文件按函数名列出全部测试，基准测试另用 `-bench`；只有基准测试时不跑普通测试，没有
/// 测试时不能运行。
#[test]
fn go_test_file_runs_every_function_in_it() {
    let folder = Path::new("/repo");
    let path = Path::new("/repo/app/a_test.go");
    let text = "func TestA(t *testing.T) {}\n\
        func helper() {}\n\
        func TestB(t *testing.T) {}\n\
        func BenchmarkC(b *testing.B) {}\n";
    let config = test_fn::file_test_config(text, path, folder).unwrap();
    assert_eq!(config.name, "a_test.go");
    assert_eq!(
        config.args,
        ["-run", "^(TestA|TestB)$", "-bench", "^BenchmarkC$", "."]
    );
    assert_eq!(config.cwd.as_deref(), Some("app"));
    let benches = "func BenchmarkC(b *testing.B) {}\nfunc BenchmarkD(b *testing.B) {}\n";
    let config = test_fn::file_test_config(benches, path, folder).unwrap();
    assert_eq!(
        config.args,
        ["-run", "^$", "-bench", "^(BenchmarkC|BenchmarkD)$", "."]
    );
    assert!(test_fn::file_test_config("package app\n", path, folder).is_none());
}

/// Go：文件中有测试时 `package` 行有一项运行整个文件，没有测试时没有。
#[test]
fn go_package_line_runs_the_whole_file() {
    let text = "// Code generated.\n\npackage core\n\nfunc TestA(t *testing.T) {}\n";
    assert_eq!(test_fn::file_entry_line("a_test.go", text), Some(2));
    assert_eq!(
        test_fn::file_entry_line("a_test.go", "package core\n\nfunc helper() {}\n"),
        None
    );
}

/// Blood：只认行首的 `test "标题"`，标题还原转义后与 `blood test -k` 匹配的文字相同；转义写错的不算。
#[test]
fn blood_tests_are_found_with_decoded_titles() {
    let text = r##"namespace app.a_tests
test "one" { assert ok() }
@tag("slow")
test "cost $0, \"q\" it's" (seed: u64) {
}
test "price ${1} $$x \u{41}\x42 tab\t." {}
test r#"raw "q" \n"# {}
test r"C:\dir" {}
    test "indented" {}
test "bad \q" {}
test "open
test "" {}
testing "x" {}
fn test_helper() {}
"##;
    let names: Vec<_> = (test_fn::tests_in("main.blood", text).into_iter())
        .map(|(line, name, ..)| (line, name))
        .collect();
    assert_eq!(
        names,
        [
            (1, "one".into()),
            (3, "cost $0, \"q\" it's".into()),
            (5, "price ${1} $x AB tab\t.".into()),
            (6, "raw \"q\" \\n".into()),
            (7, "C:\\dir".into()),
        ]
    );
}

/// Blood：在文件所在的目录中按完整标题只跑一个测试；只有 `_tests.blood` 可以整个运行。
#[test]
fn blood_test_runs_one_title_or_the_whole_tests_file() {
    let folder = Path::new("/repo");
    let path = Path::new("/repo/std/a_tests.blood");
    let text = "/// Doc.\nnamespace std.a_tests\n\ntest \"-x $HOME\" {}\n";
    let config = test_fn::blood_test_config(text, path, folder).unwrap();
    assert_eq!(config.name, "-x $HOME");
    assert_eq!(config.cwd.as_deref(), Some("std"));
    assert_eq!(
        command_line(&config, ShellKind::Posix),
        "blood test a_tests.blood '-k=-x $HOME' --exact"
    );
    let config = test_fn::file_test_config(text, path, folder).unwrap();
    assert_eq!(config.name, "a_tests.blood");
    assert_eq!(config.args, ["a_tests.blood"]);
    assert_eq!(test_fn::file_entry_line("a_tests.blood", text), Some(1));

    let main = Path::new("/repo/std/main.blood");
    assert!(test_fn::blood_test_config(text, main, folder).is_some());
    assert!(test_fn::file_test_config(text, main, folder).is_none());
    assert_eq!(test_fn::file_entry_line("main.blood", text), None);
    assert!(test_fn::file_test_config("namespace std.a_tests\n", path, folder).is_none());
}

/// Rust：测试属性下面的函数，带上文件内的 `mod` 路径；`#[ignore]` 写在前后都算，`mod` 结束后不再计入。
#[test]
fn rust_test_functions_carry_inline_module_path() {
    let text = "fn plain() {}\n\
        #[cfg(test)]\n\
        mod tests {\n\
        \x20   #[test]\n\
        \x20   fn one() {}\n\
        \n\
        \x20   mod nested {\n\
        \x20       #[ignore]\n\
        \x20       #[tokio::test(flavor = \"multi_thread\")]\n\
        \x20       async fn two() {}\n\
        \x20   }\n\
        \x20   #[test]\n\
        \x20   #[ignore = \"slow\"]\n\
        \x20   pub(crate) fn three() {}\n\
        \x20   #[derive(Debug)]\n\
        \x20   struct NotATest;\n\
        \x20   fn helper() {}\n\
        }\n\
        #[test]\n\
        fn top() {}\n";
    let found = test_fn::tests_in("a.rs", text);
    assert_eq!(
        found,
        [
            (4, "one".into(), "tests".into(), false, false),
            (9, "two".into(), "tests::nested".into(), false, true),
            (13, "three".into(), "tests".into(), false, true),
            (19, "top".into(), String::new(), false, false),
        ]
    );
}

/// Rust：文件属于哪个编译目标、在目标中的模块路径。
#[test]
fn rust_target_follows_cargo_layout() {
    let target = |rel, lib| test_fn::rust_target_of(rel, lib);
    let strings = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        target("src/app/terminal/run/tests.rs", true),
        Some((
            strings(&["--lib"]),
            strings(&["app", "terminal", "run", "tests"])
        ))
    );
    assert_eq!(
        target("src/lib.rs", true),
        Some((strings(&["--lib"]), vec![]))
    );
    assert_eq!(
        target("src/run/mod.rs", true),
        Some((strings(&["--lib"]), strings(&["run"])))
    );
    assert_eq!(target("src/main.rs", false), Some((vec![], vec![])));
    assert_eq!(target("src/main.rs", true), None);
    assert_eq!(
        target("src/bin/tool.rs", true),
        Some((strings(&["--bin", "tool"]), vec![]))
    );
    assert_eq!(
        target("tests/api.rs", true),
        Some((strings(&["--test", "api"]), vec![]))
    );
    assert_eq!(target("benches/speed.rs", true), None);
}

/// Rust：在包目录中按完整路径精确运行一个测试，带 `#[ignore]` 的也运行。
#[test]
fn rust_test_runs_exact_path_in_its_package() {
    let dir = std::env::temp_dir().join(format!("winc-test-fn-{}", std::process::id()));
    let package = dir.join("crates/core");
    std::fs::create_dir_all(package.join("src/run")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    std::fs::write(package.join("Cargo.toml"), "[package]\nname = \"core\"\n").unwrap();
    std::fs::write(package.join("src/lib.rs"), "").unwrap();
    let path = package.join("src/run/tests.rs");
    let text = "mod inner {\n    #[test]\n    #[ignore]\n    fn slow() {}\n}\n";
    let config = test_fn::rust_test_config(text, &path, &dir).unwrap();
    assert_eq!(config.command, "cargo test");
    assert_eq!(
        config.args,
        [
            "--lib",
            "--",
            "run::tests::inner::slow",
            "--exact",
            "--nocapture",
            "--include-ignored"
        ]
    );
    assert_eq!(config.cwd.as_deref(), Some("crates/core"));
    let _ = std::fs::remove_dir_all(&dir);
}
