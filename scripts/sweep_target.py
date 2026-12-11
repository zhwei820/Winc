#!/usr/bin/env python3
"""删除 target 里过时的 Cargo 构建单元，只留近期构建用到的。

Cargo 在 deps/、build/、.fingerprint/、examples/ 下把每个编译单元命名为
`<名字>-<16 位十六进制哈希>`；依赖版本、feature、rustflags 一变就出新哈希，旧的永远不删。
单元里任一文件被读或写过（atime/mtime）就算用过：一次新构建会读它依赖的每个单元的 .fingerprint。
保留窗口从每个 profile 自己最新的活动往回算，不从现在算，所以闲置一个月的 profile 不会被整个清掉。

用法：python3 scripts/sweep_target.py [--dry-run] [--keep-days N] [target 目录...]
"""

import argparse
import os
import re
import shutil
import sys

DAY_SECS = 86_400
UNIT_DIRS = ("deps", "build", ".fingerprint", "examples")
UNIT_HASH = re.compile(r"-([0-9a-f]{16})(?:\.|$)")


def walk(p, acc):
    try:
        st = os.lstat(p)
    except OSError:
        return
    acc["last_used"] = max(acc["last_used"], st.st_atime, st.st_mtime)
    if os.path.isdir(p) and not os.path.islink(p):
        try:
            names = os.listdir(p)
        except OSError:
            return
        for name in names:
            walk(os.path.join(p, name), acc)
    else:
        acc["bytes"] += st.st_size


def find_profiles(target_dir):
    profiles = []

    # target/<profile> 和 target/<triple>/<profile>
    def visit(d, depth):
        if os.path.isdir(os.path.join(d, ".fingerprint")):
            profiles.append(d)
        if depth == 0:
            return
        for e in os.scandir(d):
            if e.is_dir(follow_symlinks=False) and not e.name.startswith("."):
                visit(e.path, depth - 1)

    visit(target_dir, 2)
    return profiles


def collect_groups(profile_dir):
    groups = {}

    def add(key, p):
        g = groups.setdefault(key, {"paths": [], "bytes": 0, "last_used": 0.0})
        acc = {"bytes": 0, "last_used": 0.0}
        walk(p, acc)
        g["paths"].append(p)
        g["bytes"] += acc["bytes"]
        g["last_used"] = max(g["last_used"], acc["last_used"])

    for sub in UNIT_DIRS:
        d = os.path.join(profile_dir, sub)
        if not os.path.isdir(d):
            continue
        for name in os.listdir(d):
            m = UNIT_HASH.search(name)
            if m:
                add(m.group(1), os.path.join(d, name))
    # incremental/<crate>-<id> 按 crate+配置区分；里面的旧会话 rustc 自己会清。
    inc = os.path.join(profile_dir, "incremental")
    if os.path.isdir(inc):
        for name in os.listdir(inc):
            add(f"incremental/{name}", os.path.join(inc, name))
    return groups


def remove(p):
    if os.path.isdir(p) and not os.path.islink(p):
        shutil.rmtree(p, ignore_errors=True)
    else:
        try:
            os.remove(p)
        except FileNotFoundError:
            pass


def gib(n):
    return f"{n / 1024**3:.2f} GiB"


def main():
    parser = argparse.ArgumentParser(description="删除 target 里过时的 Cargo 构建单元")
    parser.add_argument("--dry-run", action="store_true", help="只报告，不删除")
    parser.add_argument("--keep-days", type=float, default=3, help="保留每个 profile 最近一次构建前 N 天内用过的单元")
    parser.add_argument("target_dirs", nargs="*", default=["target"])
    args = parser.parse_args()
    if args.keep_days < 0:
        sys.exit("--keep-days 不能为负数")

    verb = "would remove" if args.dry_run else "removed"
    total_freed = 0
    for target_dir in args.target_dirs:
        if not os.path.isdir(target_dir):
            continue
        for profile_dir in find_profiles(target_dir):
            groups = collect_groups(profile_dir)
            newest = max((g["last_used"] for g in groups.values()), default=0)
            cutoff = newest - args.keep_days * DAY_SECS
            freed = removed = 0
            for g in groups.values():
                if g["last_used"] >= cutoff:
                    continue
                removed += 1
                freed += g["bytes"]
                if not args.dry_run:
                    for p in g["paths"]:
                        remove(p)
            total_freed += freed
            print(f"{profile_dir}: {verb} {removed}/{len(groups)} units, {gib(freed)}")

    print(
        f"{'Would free' if args.dry_run else 'Freed'} {gib(total_freed)} "
        f"(kept units used within {args.keep_days:g} days of each profile's last build)"
    )


if __name__ == "__main__":
    main()
