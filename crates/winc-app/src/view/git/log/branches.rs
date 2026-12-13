//! 日志左侧的分支面板：「全部分支」和分支选择器里的各组，按文件列表的样子排成树，正在看的那一个
//! 铺选中的底色。

use super::files::{
    LABEL, Label, Lane, ROW_PAD, arrow_x, draw_laid, label_clip, lay_label, row_base,
};
use super::*;
use crate::app::git::log::RowName;
use crate::app::git::log::{BRANCH_ROW, BranchRow};
use crate::view::git::commit::draw_count_pill_in;
use crate::view::git::track::{self, Count};

/// 分支名与其后提交数之间的距离（逻辑像素）。
const COUNT_GAP: f32 = 8.0;

/// 绘制标题栏最左边显示、隐藏分支面板的按钮：面板显示着时按下的样子。
pub(super) fn draw_branches_button(
    app: &App,
    frame: &mut Frame<'_>,
    parts: &LogParts,
    hits: &mut Vec<(Rect, LogTarget)>,
) {
    let p = &*app.palette;
    let button = parts.branches_button();
    let hovered = app.pointer.hover == Hover::Log(LogTarget::BranchesToggle);
    // 按要切换到的状态画：关闭途中按钮已经弹起，打开途中已经按下。
    let on = app.state.log_branches.unwrap_or(true) && parts.branches.w > 0.0;
    draw_button(frame, p, button, button, hovered, on);
    let ink = if hovered || on { p.text } else { p.text_muted };
    icons::sidebar(frame, center(button), on, ink, button);
    hits.push((button, LogTarget::BranchesToggle));
}

/// 绘制分支面板，返回最大滚动距离（逻辑像素）；名字展开后仍写不下的行记进 `long`。
///
/// 各行按文件列表的样子排成树（见 `files::draw_file_list`）：分组标题是折叠箭头、小号淡色的组名和右
/// 端的数量徽标，组里的分支、标签和按 `/` 分出的目录缩进一层，上级各层有缩进参考线；当前分支打勾，
/// 其余分支、标签前面是淡色的记号。正在按它筛选的行铺选中的底色，没有按分支筛选时「全部分支」铺选中
/// 的底色。放不下的名字在截断处淡出，鼠标停着时展开成全名，可以伸到提交列表上面。
pub(super) fn draw_branches(
    app: &App,
    frame: &mut Frame<'_>,
    view: &LogView,
    parts: &LogParts,
    (hits, long): (&mut Vec<(Rect, LogTarget)>, &mut Vec<usize>),
) -> f32 {
    let area = parts.branches;
    if area.w <= 0.0 {
        return 0.0;
    }
    let p = &*app.palette;
    // 右边缘从标题栏顶画到面板底，可左右拖动；悬停或拖动时改为较粗的强调色线条（与列表、
    // 详情之间的分隔线相同）。
    let resizing = app.log_branches_resizing();
    let edge_hovered = app.pointer.hover == Hover::Log(LogTarget::BranchesEdge);
    let edge_top = parts.header.y;
    let edge_h = area.bottom() - edge_top;
    if resizing || edge_hovered {
        frame.rect(
            Rect::new(area.right() - 1.5, edge_top, 2.0, edge_h),
            p.accent,
        );
    } else {
        frame.rect(
            Rect::new(area.right() - 1.0, edge_top, 1.0, edge_h),
            p.separator,
        );
    }
    let area = Rect::new(area.x, area.y, area.w - 1.0, area.h);
    // 打开、关闭途中面板只露出右边一段：各行按完整的宽度排，跟着右边缘从左边滑进、滑出。
    let full = parts.branches_w - 1.0;
    let slid = Rect::new(area.right() - full, area.y, full, area.h);
    // 展开、收起途中按行数较多的那一版画（见 `PanelFold`）。
    let fold = app.git.log.branch_fold.as_ref();
    let rows = fold.map_or_else(|| app.log_branch_rows(), |f| f.rows.clone());
    let opened = parts.branches.w >= parts.branches_w;
    let lane = Lane {
        names: &app.git.log.branch_names,
        content: (slid.x + 6.0 + ROW_PAD, slid.w - 12.0 - 2.0 * ROW_PAD),
        clip: area,
        // 全名可以伸到提交列表上面，右边留 8 逻辑像素；打开、关闭途中不伸出。
        spill: opened.then_some(parts.list.right() - 8.0),
    };
    let filter = &view.query.branches;
    let top = area.y + LOG_LIST_PAD - drawn_scroll(app.git.log.branches_scroll);
    let idle = app.idle_pointer();
    let mut spills = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (y, clip) = fold_slot(fold, (top, i), area);
        let band = Rect::new(slid.x + 6.0, y, slid.w - 12.0, BRANCH_ROW);
        if clip.h <= 0.0 || band.bottom() < clip.y || band.y > clip.bottom() {
            continue;
        }
        let target = LogTarget::BranchRow(i);
        // 动画期间行在移动，不画悬停、不记命中范围。
        let over = |target| fold.is_none() && idle && app.pointer.hover == Hover::Log(target);
        let pull_hovered = over(LogTarget::PullBranch(i));
        let hovered = pull_hovered || over(target) || over(LogTarget::BranchExpand(i));
        let named = |name: Option<&String>| name.is_some_and(|n| filter.contains(n));
        let chosen = match row {
            BranchRow::All => filter.is_empty() && view.query.branch_scope == BranchScope::All,
            BranchRow::LocalAll => {
                filter.is_empty() && view.query.branch_scope == BranchScope::Local
            }
            BranchRow::RemoteAll => {
                filter.is_empty() && view.query.branch_scope == BranchScope::Remote
            }
            BranchRow::Branch { index, .. } => named(app.git.branches.get(*index).map(|b| &b.name)),
            BranchRow::Tag(index) => named(app.git.tags.get(*index)),
            _ => false,
        };
        let pullable = matches!(row, BranchRow::Branch { index, .. }
            if app.listed_branch_pullable(*index));
        let shown = BranchLine {
            lane: &lane,
            row: band,
            hovered,
            pullable,
            pull_hovered,
            color: row_color(p, chosen, false, hovered),
            clip,
            turned: match fold {
                Some(f) if f.parent == i => Some(f.reveal()),
                _ => None,
            },
        };
        let out = draw_branch_row(app, frame, row, &shown);
        if out.cut {
            long.push(i);
        }
        if fold.is_none() {
            let pull = out.pull.map(|button| (button, LogTarget::PullBranch(i)));
            // 拉取按钮排在整行之前；展开的名字把按钮带出面板时，随伸出的部分先于下面的提交
            // 判定。
            if let Some(spill) = out.spill.filter(|_| hovered) {
                spills.push((spill, target));
                // 按钮可以超出面板右侧，上下仍限于面板之内。
                spills.extend(pull.map(|(button, target)| {
                    let rows = Rect::new(button.x, area.y, button.w, area.h);
                    (button.intersect(rows), target)
                }));
            } else {
                hits.extend(pull.map(|(button, target)| (button.intersect(area), target)));
            }
            if let Some(toggle) = out.toggle {
                hits.push((toggle.intersect(area), LogTarget::BranchExpand(i)));
            }
            hits.push((band.intersect(area), target));
        }
    }
    // 右边缘的命中范围向两侧各扩展 3 逻辑像素，放在命中表最前面，先于各行判定；打开、关闭
    // 途中不能拖动。
    if parts.branches.w >= parts.branches_w {
        let edge = Rect::new(
            area.right() - 3.0,
            parts.header.y,
            6.0,
            area.bottom() - parts.header.y,
        );
        hits.insert(0, (edge, LogTarget::BranchesEdge));
    }
    // 伸到提交列表上面的名字遮住了右边缘和下面的提交，先判定。
    for spill in spills {
        hits.insert(0, spill);
    }
    let content = LOG_LIST_PAD + rows.len() as f32 * BRANCH_ROW + LOG_LIST_PAD;
    (content - area.h).max(0.0)
}

/// 在 `area` 里画提交视图分支一组的各行（[`App::sidebar_branch_rows`]），第一行的顶在
/// `top`；`hovered` 是鼠标所在的行。返回各行的点击范围和行号。
///
/// 各行和日志的分支面板画法相同，只是没有拉取按钮，名字不伸出侧栏。
pub(in crate::view) fn draw_tree_rows(
    app: &App,
    frame: &mut Frame<'_>,
    area: Rect,
    top: f32,
    hovered: Option<usize>,
) -> Vec<(Rect, usize)> {
    let p = &*app.palette;
    let lane = Lane {
        names: &app.git.log.branch_names,
        content: (area.x + 6.0 + ROW_PAD, area.w - 12.0 - 2.0 * ROW_PAD),
        clip: area,
        spill: None,
    };
    let mut hits = Vec::new();
    for (i, row) in app.sidebar_branch_rows().iter().enumerate() {
        let band = Rect::new(
            area.x + 6.0,
            top + i as f32 * BRANCH_ROW,
            area.w - 12.0,
            BRANCH_ROW,
        );
        if band.bottom() < area.y || band.y > area.bottom() {
            continue;
        }
        let over = hovered == Some(i);
        let line = BranchLine {
            lane: &lane,
            row: band,
            hovered: over,
            pullable: false,
            pull_hovered: false,
            color: row_color(p, false, false, over),
            clip: area,
            turned: None,
        };
        draw_branch_row(app, frame, row, &line);
        hits.push((band.intersect(area), i));
    }
    hits
}

/// 分支行尾拉取按钮的宽度（逻辑像素）：与行高相称的方形图标按钮。
const PULL_W: f32 = 22.0;

/// 分支面板里一行的位置和状态。
struct BranchLine<'a> {
    lane: &'a Lane<'a>,
    /// 行的范围（底色铺满它）。
    row: Rect,
    hovered: bool,
    /// 该行的分支能否拉取：悬停时行尾显示拉取按钮。
    pullable: bool,
    /// 指针是否在拉取按钮上。
    pull_hovered: bool,
    /// 行的底色；没有时为 `None`。
    color: Option<Color>,
    /// 能画的范围：展开、收起途中只到已露出的一段。
    clip: Rect,
    /// 这一行正在展开、收起时箭头转过的比例；没有时按是否展开画。
    turned: Option<f32>,
}

/// 一行画完的结果：名字伸出面板的那一段，名字展开后是否仍写不下，以及拉取按钮的范围。
struct BranchOut {
    spill: Option<Rect>,
    cut: bool,
    pull: Option<Rect>,
    /// 分支前面展开箭头的点击范围。
    toggle: Option<Rect>,
}

impl BranchOut {
    const NONE: BranchOut = BranchOut {
        spill: None,
        cut: false,
        pull: None,
        toggle: None,
    };
}

/// 画分支面板的一行 `row`。
fn draw_branch_row(
    app: &App,
    frame: &mut Frame<'_>,
    row: &BranchRow,
    line: &BranchLine<'_>,
) -> BranchOut {
    let p = &*app.palette;
    let (x, _) = line.lane.content;
    let band = line.row;
    let cy = band.y + BRANCH_ROW / 2.0;
    let chevron = |frame: &mut Frame<'_>, depth: usize, open: bool| {
        let turned = line.turned.unwrap_or(f32::from(u8::from(open)));
        let at = (arrow_x(x, depth), cy);
        icons::chevron_turned(frame, at, 6.0, turned * FRAC_PI_2, p.text_dim, line.clip);
    };
    let plain = |frame: &mut Frame<'_>, depth: usize| {
        row_base(
            app,
            frame,
            line.lane,
            (band, depth, band.x),
            line.color,
            line.clip,
        );
    };
    let group = |frame: &mut Frame<'_>, title: &str, count: usize, open: bool| {
        plain(frame, 0);
        chevron(frame, 0, open);
        let text = arrow_x(x, 0) + 10.0;
        ui_text_small(frame, app, text, band, title, p.text_dim, line.clip);
        let colors = (p.hover, p.text_muted);
        draw_count_pill_in(app, frame, band, &count.to_string(), colors, line.clip);
        BranchOut::NONE
    };
    match row {
        BranchRow::All | BranchRow::LocalAll | BranchRow::RemoteAll => {
            plain(frame, 0);
            let text = arrow_x(x, 0) + 10.0;
            let title = match row {
                BranchRow::LocalAll => t!("git-log-local-branches"),
                BranchRow::RemoteAll => t!("git-log-remote-branches"),
                _ => t!("git-log-all-branches"),
            };
            ui_text(frame, app, text, band, title, p.text, line.clip);
            if matches!(row, BranchRow::RemoteAll) {
                let divider = Rect::new(band.x + 8.0, band.bottom() - 1.0, band.w - 16.0, 1.0);
                frame.rect_clipped(divider, 0.0, p.separator, line.clip);
            }
            BranchOut::NONE
        }
        BranchRow::Locals {
            recent,
            count,
            open,
        } => {
            let title = match recent {
                true => t!("git-branch-picker-recent"),
                false => t!("git-branch-picker-other"),
            };
            group(frame, title, *count, *open)
        }
        BranchRow::Remotes { count, open } => {
            group(frame, t!("git-branch-picker-remote"), *count, *open)
        }
        BranchRow::Tags { count, open } => {
            group(frame, t!("git-branch-picker-tags"), *count, *open)
        }
        // 分组里的目录：同文件列表的目录行，箭头、打开或合上的文件夹和名字。
        BranchRow::Folder {
            remote,
            path,
            label,
            depth,
            open,
            ..
        } => {
            let depth = depth + 1;
            let icon = arrow_x(x, depth) + 10.0;
            let key = RowName::Ref(format!("{remote}/{path}/"));
            let text = (label.as_str(), None);
            let out = draw_ref_name(app, frame, line, (key, true, text), (icon, depth), &[]);
            chevron(frame, depth, *open);
            if app.deleting_branch_folder() == Some((*remote, path.as_str())) {
                let at = (icon + icons::FOLDER_WIDTH / 2.0, cy);
                icons::spinner(frame, at, 5.0, icons::spin_turn(), p.text_dim, line.clip);
            } else {
                icons::folder(
                    frame,
                    (icon, (cy - 6.0).round()),
                    *open,
                    p.folder,
                    line.clip,
                );
            }
            out
        }
        // 当前分支打勾，其余分支前面是淡色的分支记号（远程分支用远程的记号）。
        BranchRow::Branch {
            index,
            depth,
            label,
        } => {
            let depth = depth + 1;
            let icon = arrow_x(x, depth) + 10.0;
            let branch = app.git.branches.get(*index);
            let key = RowName::Ref(branch.map_or_else(String::new, |b| b.name.clone()));
            let text = (label.as_str(), None);
            // 有上游的本地分支名后跟着和上游差的提交数；远程分支、没有上游的不标。
            let counts = branch
                .filter(|b| !b.remote && b.upstream.is_some())
                .map(|b| track::counts(u32::from(b.ahead), u32::from(b.behind)))
                .unwrap_or_default();
            let mut out =
                draw_ref_name(app, frame, line, (key, false, text), (icon, depth), &counts);
            let open = branch.is_some_and(|b| app.git.log.branch_tree.is_open(&b.name));
            chevron(frame, depth, open);
            let arrow = arrow_x(x, depth);
            out.toggle = Some(Rect::new(arrow - 7.0, band.y, 14.0, band.h));
            let at = (icon + icons::FOLDER_WIDTH / 2.0, cy);
            match branch {
                Some(b) if b.current => icons::check(frame, at, 9.0, p.accent, line.clip),
                Some(b) => {
                    let mark = match b.remote {
                        true => icons::RefMark::Remote,
                        false => icons::RefMark::Branch,
                    };
                    icons::ref_icon(frame, mark, at, p.text_dim, line.clip);
                }
                None => {}
            }
            out
        }
        BranchRow::Tag(index) => {
            let icon = arrow_x(x, 1) + 10.0;
            let tag = app.git.tags.get(*index).map_or("", String::as_str);
            let key = RowName::Ref(format!("refs/tags/{tag}"));
            let out = draw_ref_name(app, frame, line, (key, false, (tag, None)), (icon, 1), &[]);
            let at = (icon + icons::FOLDER_WIDTH / 2.0, cy);
            icons::ref_icon(frame, icons::RefMark::Tag, at, p.text_dim, line.clip);
            out
        }
        BranchRow::TreeCommit {
            branch,
            commit,
            depth,
            open,
        } => {
            let depth = depth + 1;
            let icon = arrow_x(x, depth) + 10.0;
            let tree = &app.git.log.branch_tree;
            let Some(found) = tree.commit(branch, *commit) else {
                return BranchOut::NONE;
            };
            let refs = commit_refs(found, branch);
            let key = RowName::Ref(format!("{branch}\0{}", found.oid));
            let text = (found.subject.as_str(), refs.as_deref());
            let out = draw_ref_name(app, frame, line, (key, false, text), (icon, depth), &[]);
            chevron(frame, depth, *open);
            let at = (icon + icons::FOLDER_WIDTH / 2.0, cy);
            let dot = Rect::new(at.0 - 3.5, at.1 - 3.5, 7.0, 7.0);
            frame.rect_clipped(dot, 3.5, p.text_dim, line.clip);
            out
        }
        BranchRow::TreeDir { label, depth } => {
            let depth = depth + 1;
            let icon = arrow_x(x, depth) + 10.0;
            let key = RowName::Dir(label.clone());
            let out = draw_ref_name(
                app,
                frame,
                line,
                (key, true, (label, None)),
                (icon, depth),
                &[],
            );
            icons::folder(frame, (icon, (cy - 6.0).round()), true, p.folder, line.clip);
            out
        }
        BranchRow::TreeFile {
            branch,
            commit,
            file,
            depth,
        } => {
            let depth = depth + 1;
            let icon = arrow_x(x, depth) + 10.0;
            let tree = &app.git.log.branch_tree;
            let Some(changed) =
                (tree.commit(branch, *commit)).and_then(|c| tree.file(&c.oid, *file))
            else {
                return BranchOut::NONE;
            };
            let name = winc_editor::display_name(&changed.path).into_owned();
            let key = RowName::File(changed.path.clone());
            let letter = changed.change.letter().to_string();
            let ink = git_color(p, changed.change);
            let text = (name.as_str(), Some(letter.as_str()));
            let out = draw_named(
                app,
                frame,
                line,
                (key, false, text, ink),
                (icon, depth),
                &[],
            );
            draw_file_icon(frame, p, (icon + 1.5, cy), &name, line.clip);
            out
        }
        BranchRow::TreeNote { text, depth } => {
            plain(frame, depth + 1);
            let at = arrow_x(x, depth + 1) + 10.0;
            ui_text_small(frame, app, at, band, text, p.text_dim, line.clip);
            BranchOut::NONE
        }
        BranchRow::Create(_) | BranchRow::CurrentHead(_) => BranchOut::NONE,
    }
}

/// 画一行的底色、缩进参考线和名字（`key`、是否目录、文字）：图标从 `icon` 开始，在树里的第
/// `depth` 层。名字放不下时同文件列表在截断处淡出，鼠标停着时展开成全名。
///
/// `counts` 是本地分支和上游差的提交数，紧跟在名字后面：先给它留出宽度，行窄时截短的是名字，
/// 鼠标停着展开全名时也不盖住它。
fn draw_ref_name(
    app: &App,
    frame: &mut Frame<'_>,
    line: &BranchLine<'_>,
    (key, folder, text): (RowName, bool, (&str, Option<&str>)),
    at: (f32, usize),
    counts: &[Count],
) -> BranchOut {
    let ink = app.palette.text;
    draw_named(app, frame, line, (key, folder, text, ink), at, counts)
}

/// 同 [`draw_ref_name`]，名字用 `ink` 的颜色（改动的文件按变化着色）。
fn draw_named(
    app: &App,
    frame: &mut Frame<'_>,
    line: &BranchLine<'_>,
    (key, folder, text, ink): (RowName, bool, (&str, Option<&str>), Color),
    (icon, depth): (f32, usize),
    counts: &[Count],
) -> BranchOut {
    let band = line.row;
    let left = icon + LABEL;
    let counts_w = match counts.is_empty() {
        true => 0.0,
        false => COUNT_GAP + track::width(frame, app.fonts.ui_small, counts),
    };
    let pull = line.pullable && line.hovered;
    let reserve = counts_w + if pull { COUNT_GAP + PULL_W } else { 0.0 };
    let label = Label {
        key,
        folder,
        text,
        color: ink,
        span: (left, (band.right() - ROW_PAD - reserve).max(left)),
        query: app.git.log.branch_filter.text(),
    };
    let edge = line.lane.spill.unwrap_or(band.right() - ROW_PAD);
    let lane = Lane {
        spill: (reserve > 0.0)
            .then(|| (edge - reserve).max(left))
            .or(line.lane.spill),
        ..*line.lane
    };
    let laid = lay_label(app, frame, &lane, (&label, band, line.hovered));
    let place = (band, depth, laid.end + reserve);
    let spill = row_base(app, frame, line.lane, place, line.color, line.clip);
    let clip = label_clip(&lane, line.clip);
    draw_laid(app, frame, (&label, &laid, band), line.color, clip);
    let at = (laid.end + COUNT_GAP, band);
    let clip = label_clip(line.lane, line.clip);
    track::draw(frame, app, at, counts, clip, |side| {
        track::ink(&app.palette, side)
    });
    // 按钮在行尾；展开的名字超出面板时跟在计数之后。
    let pull = pull.then(|| {
        let after = laid.end + counts_w + COUNT_GAP;
        let x = (band.right() - PULL_W - 2.0).max(after);
        Rect::new(x, band.y + 2.0, PULL_W, band.h - 4.0)
    });
    if let Some(button) = pull {
        if line.pull_hovered {
            draw_button(frame, &app.palette, button, clip, true, false);
        }
        let center = (button.x + button.w / 2.0, button.y + button.h / 2.0);
        icons::pull_small(frame, center, app.palette.text_muted, clip);
    }
    BranchOut {
        spill,
        cut: laid.cut,
        pull,
        toggle: None,
    }
}

/// 展开的分支 `branch` 下一个提交后面淡色写的引用：别的分支、标签，以及这个分支的上游所在
/// 的提交上写远程名；分支自己指着的那一个不写。
fn commit_refs(commit: &Commit, branch: &str) -> Option<String> {
    let names: Vec<String> = (commit.labels().into_iter())
        .filter_map(|(r, remote)| {
            let name = r.name()?;
            match (name == branch, remote) {
                (true, Some(remote)) => Some(format!("⟪{remote}⟫")),
                (true, None) => None,
                (false, _) => Some(r.label(remote)),
            }
        })
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}
