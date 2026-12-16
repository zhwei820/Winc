.DEFAULT_GOAL := help
.PHONY: help dev run release install windows import-vscode test test-all lint doc bench tidy sweep clean

# `--new-instance`：不把打开请求交给已经在运行的 winc，调试版自己开窗口。
ARGS ?= .

help: ## 列出可用的命令
	@awk 'BEGIN {FS = ":.*## "} /^[a-z-]+:.*## / {printf "  \033[36m%-10s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)

# 内置终端的辅助进程 `winc-pty` 是单独的可执行文件，`cargo run` 不会构建它，要放在 winc 旁边。
dev: ## 构建并运行调试版（ARGS=路径，默认当前目录）
	cargo build -p winc-pty
	cargo run -- --new-instance $(ARGS)

release: ## 构建并运行发布版（ARGS=路径，默认当前目录）
	cargo build --release -p winc-pty
	cargo run --release -- --new-instance $(ARGS)

# 和应用菜单里「安装命令行工具」一样：`winc` 链接到应用包里的程序，从终端打开时由应用包启动。
APP_DIR ?= /Applications
BIN_DIR ?= /usr/local/bin

install: ## 构建发布版应用，装到 APP_DIR（默认 /Applications），命令 winc 链接到 BIN_DIR（仅 macOS）
	@test "$$(uname)" = Darwin || { echo "make install 只支持 macOS"; exit 1; }
	cargo xtask app
	rm -rf "$(APP_DIR)/winc.app"
	ditto target/release/bundle/winc.app "$(APP_DIR)/winc.app"
	@if [ -w "$(BIN_DIR)" ] || { [ ! -e "$(BIN_DIR)" ] && mkdir -p "$(BIN_DIR)" 2>/dev/null; }; then \
		ln -sfn "$(APP_DIR)/winc.app/Contents/MacOS/winc" "$(BIN_DIR)/winc"; \
	else \
		sudo mkdir -p "$(BIN_DIR)" && sudo ln -sfn "$(APP_DIR)/winc.app/Contents/MacOS/winc" "$(BIN_DIR)/winc"; \
	fi
	@echo "已安装 $(APP_DIR)/winc.app，命令 $(BIN_DIR)/winc"

# MSI 要 WiX 3，只能在 Windows 上打，这里不出；安装包未签名。
windows: ## 交叉编译并打出 Windows NSIS 安装包（TARGET=x86_64-pc-windows-msvc 或 aarch64-pc-windows-msvc）
	release/windows/cross.sh $(or $(TARGET),x86_64-pc-windows-msvc)

# winc 开着时也可以导入：winc 写状态前会重新读文件；新窗口里看得到导入的目录。
import-vscode: ## 把 VS Code 打开过的文件夹并入最近目录（FROM=VS Code 的 User 目录，DRY=1 只列出）
	cargo xtask vscode-recents $(if $(FROM),--from "$(FROM)") $(if $(DRY),--dry-run)

test: ## 测试 HEAD 以来改动涉及的 crate
	cargo xtask test

test-all: ## 测试整个 workspace
	cargo xtask test --all

lint: ## clippy，警告即失败
	cargo clippy --workspace --all-targets -- -D warnings

doc: ## 生成文档，警告即失败
	RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

bench: ## 启动、内存、滚动的性能基准
	cargo xtask bench

tidy: ## 清掉调试构建里过时的目标文件
	cargo xtask tidy

# 保留每个 profile 最近一次构建前 KEEP_DAYS 天内读写过的单元；DRY_RUN=1 只报告。
sweep: ## 删除过时的构建单元，保留近期构建用到的（KEEP_DAYS=1，DRY_RUN=1 只报告）
	python3 scripts/sweep_target.py --keep-days $(or $(KEEP_DAYS),1) $(if $(filter 1,$(DRY_RUN)),--dry-run) $(or $(TARGET_DIRS),target)

clean: ## 删除整个 target 目录（构建缓存和产物，含打好的 winc.app）
	cargo clean

