.DEFAULT_GOAL := help
.PHONY: help dev run release test test-all lint doc bench tidy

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
