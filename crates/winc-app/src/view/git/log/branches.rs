//! 日志左侧的分支面板：分支和标签按文件列表的样子排成树，相邻的选中行连成一块。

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

/// 分支面板顶部留白（逻辑像素）：紧贴分支搜索框，避免过大空白。
const BRANCH_TOP_PAD: f32 = 4.0;

/// 绘制分支面板，返回最大滚动距离（逻辑像素）；名字展开后仍写不下的行记进 `long`。
///
/// 各行按文件列表的样子排成树（见 `files::draw_file_list`）：分组标题是折叠箭头、小号淡色的组名和右
/// 端的数量徽标，组里的分支、标签和按 `/` 分出的目录缩进一层。当前分支打勾，其余分支、标签前面
/// 是淡色的记号。放不下的名字在截断处淡出，鼠标停着时展开成全名，可以伸到提交列表上面。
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
    // 打开、关闭途中面板只露出右边一段：各行按完整的宽度排，跟着右边缘从左边滑进、滑出。
    let full = parts.branches_w;
    let slid = LogParts::branch_content(Rect::new(area.right() - full, area.y, full, area.h));
    let area = Rect::new(area.x, area.y, area.w - 1.0, area.h);
    let filter = &view.query.branches;
    // 展开、收起途中按行数较多的那一版画（见 `PanelFold`）。
    let fold = app.git.log.branch_fold.as_ref();
    let rows = fold.map_or_else(|| app.log_branch_rows(), |f| f.rows.clone());
    let is_selected = |i: usize| {
        rows.get(i).is_some_and(|row| {
            filter
                .iter()
                .any(|name| app.log_reference_matches(row, name))
        })
    };
    let opened = parts.branches.w >= full;
    let lane = Lane {
        names: &app.git.log.branch_names,
        content: (slid.x + ROW_PAD, (slid.w - 2.0 * ROW_PAD).max(0.0)),
        clip: area,
        // 全名可以伸到提交列表上面，右边留 8 逻辑像素；打开、关闭途中不伸出。
        spill: opened.then_some(parts.list.right() - 8.0),
    };
    let top = area.y + BRANCH_TOP_PAD - drawn_scroll(app.git.log.branches_scroll);
    let idle = app.idle_pointer();
    let mut spills = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (y, clip) = fold_slot(fold, (top, i), area);
        let band = Rect::new(slid.x, y, slid.w, BRANCH_ROW);
        if clip.h <= 0.0 || band.bottom() < clip.y || band.y > clip.bottom() {
            continue;
        }
        let target = LogTarget::BranchRow(i);
        // 折叠行及其上方的行位置不变，动画期间也能立即再次点击。
        let stable = fold.is_none_or(|f| i <= f.parent);
        let over = |target| stable && idle && app.pointer.hover == Hover::Log(target);
        let star_hovered = over(LogTarget::StarBranch(i));
        let hovered = star_hovered || over(target) || over(LogTarget::BranchExpand(i));
        let chosen = is_selected(i);
        let (starable, starred) = match row {
            BranchRow::Branch { index, .. } => (
                true,
                app.git
                    .branches
                    .get(*index)
                    .is_some_and(|b| app.is_favorite_branch(b)),
            ),
            _ => (false, false),
        };
        let shown = BranchLine {
            lane: &lane,
            row: band,
            hovered,
            starable,
            starred,
            star_hovered,
            color: row_color(p, chosen, false, hovered),
            radii: row_radii(i, chosen, is_selected),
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
        if stable {
            // 星标按钮排在整行之前；长分支名伸出面板时，星标后于 `spill` 入队（下文倒序插到队首）
            // 以确保星标始终先于 `spill` 命中。
            if let Some(spill) = out.spill.filter(|_| hovered) {
                spills.push((spill, target));
                if let Some(button) = out.star {
                    spills.push((button.intersect(area), LogTarget::StarBranch(i)));
                }
            } else if let Some(button) = out.star {
                hits.push((button.intersect(area), LogTarget::StarBranch(i)));
            }
            if let Some(toggle) = out.toggle {
                hits.push((toggle.intersect(area), LogTarget::BranchExpand(i)));
            }
            hits.push((band.intersect(area), target));
        }
    }
    // 右边缘的命中范围向两侧各扩展 3 逻辑像素，放在命中表最前面，先于各行判定；打开、关闭
    // 途中不能拖动。
    if opened {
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
    let content = BRANCH_TOP_PAD + rows.len() as f32 * BRANCH_ROW + LOG_LIST_PAD;
    (content - area.h).max(0.0)
}

/// 在 `area` 里画提交视图分支一组的各行（[`App::sidebar_branch_rows`]），第一行的顶在
/// `top`；`hovered` 是鼠标所在的行。返回各行的点击范围和行号。
///
/// 各行和日志的分支面板画法相同，只是没有收藏星标，名字不伸出侧栏。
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
            starable: false,
            starred: false,
            star_hovered: false,
            color: row_color(p, false, false, over),
            radii: row_radii(i, false, |_| false),
            clip: area,
            turned: None,
        };
        draw_branch_row(app, frame, row, &line);
        hits.push((band.intersect(area), i));
    }
    hits
}

/// 分支行收藏星标按钮的宽度（逻辑像素）：与行高相称的方形图标按钮。
const STAR_W: f32 = 22.0;

/// 分支面板里一行的位置和状态。
struct BranchLine<'a> {
    lane: &'a Lane<'a>,
    /// 行的范围（底色铺满它）。
    row: Rect,
    hovered: bool,
    /// 该行是否支持收藏（仅分支行）。
    starable: bool,
    /// 该分支是否已收藏。
    starred: bool,
    /// 指针是否在收藏星标按钮上。
    star_hovered: bool,
    /// 行的底色；没有时为 `None`。
    color: Option<Color>,
    radii: [f32; 4],
    /// 能画的范围：展开、收起途中只到已露出的一段。
    clip: Rect,
    /// 这一行正在展开、收起时箭头转过的比例；没有时按是否展开画。
    turned: Option<f32>,
}

/// 一行画完的结果：名字伸出面板的那一段，名字展开后是否仍写不下，以及左侧星标按钮的范围。
struct BranchOut {
    spill: Option<Rect>,
    cut: bool,
    star: Option<Rect>,
    /// 分支前面展开箭头的点击范围。
    toggle: Option<Rect>,
}

impl BranchOut {
    const NONE: BranchOut = BranchOut {
        spill: None,
        cut: false,
        star: None,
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
    // 组下第 `depth` 层的折叠箭头位置；图标在它右边 8 逻辑像素。
    let indent = |depth: usize| x + 14.0 + depth as f32 * 14.0;
    let chevron = |frame: &mut Frame<'_>, at: f32, open: bool| {
        let turned = line.turned.unwrap_or(f32::from(u8::from(open)));
        icons::chevron_turned(
            frame,
            (at, cy),
            6.0,
            turned * FRAC_PI_2,
            p.text_dim,
            line.clip,
        );
    };
    let group = |frame: &mut Frame<'_>, title: &str, count: usize, open: bool| {
        row_base(
            app,
            frame,
            line.lane,
            (band, 0, band.x),
            line.color,
            line.radii,
            line.clip,
        );
        chevron(frame, arrow_x(x, 0), open);
        let text = arrow_x(x, 0) + 10.0;
        ui_text_small(frame, app, text, band, title, p.text_dim, line.clip);
        let colors = (p.hover, p.text_muted);
        draw_count_pill_in(app, frame, band, &count.to_string(), colors, line.clip);
        BranchOut::NONE
    };
    match row {
        BranchRow::Favorites { count, open } => {
            group(frame, t!("git-branch-picker-favorites"), *count, *open)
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
        // 分组里的目录：紧凑缩进一级，箭头紧接组名首字下方，不再过深右移。
        BranchRow::Folder {
            remote,
            path,
            label,
            depth,
            open,
            ..
        } => {
            let ax = indent(*depth);
            let icon = ax + 8.0;
            let key = RowName::Ref(format!("{remote}/{path}/"));
            // 默认推送远程那一层名字后面淡色写「默认」；它只有一级，不必按目录画「/」。
            let default = *remote && app.git.push_default.as_deref() == Some(path.as_str());
            let mark = default.then(|| t!("git-remote-default-mark"));
            let text = (label.as_str(), mark);
            let out = draw_ref_name(app, frame, line, (key, !default, text), icon, &[]);
            chevron(frame, ax, *open);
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
            let icon = indent(*depth) + 8.0;
            let branch = app.git.branches.get(*index);
            let key = RowName::Ref(branch.map_or_else(String::new, |b| b.name.clone()));
            let text = (label.as_str(), None);
            // 有上游的本地分支名后跟着和上游差的提交数；远程分支、没有上游的不标。
            let counts = branch
                .filter(|b| !b.remote && b.upstream.is_some())
                .map(|b| track::counts(u32::from(b.ahead), u32::from(b.behind)))
                .unwrap_or_default();
            let mut out = draw_ref_name(app, frame, line, (key, false, text), icon, &counts);
            let open = branch.is_some_and(|b| app.git.log.branch_tree.is_open(&b.name));
            let arrow = indent(*depth);
            chevron(frame, arrow, open);
            out.toggle = Some(Rect::new(arrow - 7.0, band.y, 14.0, band.h));
            let at = (icon + icons::FOLDER_WIDTH / 2.0, cy);
            let show_star = line.starable && (line.starred || line.hovered);
            let current = branch.is_some_and(|b| b.current);
            // 非当前分支：星标原地替换分支图标，避免双图标堆砌；当前分支保留对勾，星标置于最左列。
            if current {
                icons::check(frame, at, 9.0, p.accent, line.clip);
            } else if !show_star && let Some(b) = branch {
                let mark = match b.remote {
                    true => icons::RefMark::Remote,
                    false => icons::RefMark::Branch,
                };
                icons::ref_icon(frame, mark, at, p.text_dim, line.clip);
            }
            let star = show_star.then(|| {
                let cx = if current { arrow_x(x, 0) } else { at.0 };
                let sx = (cx - STAR_W / 2.0).max(band.x + 2.0);
                let button = Rect::new(sx, band.y + 2.0, STAR_W, band.h - 4.0);
                // 不再在行底色之上叠画第二层灰色底框，悬停时以琥珀色高亮星标本身。
                let ink = if line.starred || line.star_hovered {
                    p.warning
                } else {
                    p.text_dim
                };
                icons::star(
                    frame,
                    (button.x + button.w / 2.0, cy),
                    line.starred,
                    ink,
                    line.clip,
                );
                button
            });
            BranchOut { star, ..out }
        }
        BranchRow::Tag(index) => {
            let icon = x + 22.0;
            let tag = app.git.tags.get(*index).map_or("", String::as_str);
            let key = RowName::Ref(format!("refs/tags/{tag}"));
            let out = draw_ref_name(app, frame, line, (key, false, (tag, None)), icon, &[]);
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
            let ax = indent(*depth);
            let icon = ax + 8.0;
            let tree = &app.git.log.branch_tree;
            let Some(found) = tree.commit(branch, *commit) else {
                return BranchOut::NONE;
            };
            let refs = commit_refs(found, branch);
            let key = RowName::Ref(format!("{branch}\0{}", found.oid));
            let text = (found.subject.as_str(), refs.as_deref());
            let out = draw_ref_name(app, frame, line, (key, false, text), icon, &[]);
            chevron(frame, ax, *open);
            let at = (icon + icons::FOLDER_WIDTH / 2.0, cy);
            let dot = Rect::new(at.0 - 3.5, at.1 - 3.5, 7.0, 7.0);
            frame.rect_clipped(dot, 3.5, p.text_dim, line.clip);
            out
        }
        BranchRow::TreeDir { label, depth } => {
            let icon = indent(*depth) + 8.0;
            let key = RowName::Dir(label.clone());
            let out = draw_ref_name(app, frame, line, (key, true, (label, None)), icon, &[]);
            icons::folder(frame, (icon, (cy - 6.0).round()), true, p.folder, line.clip);
            out
        }
        BranchRow::TreeFile {
            branch,
            commit,
            file,
            depth,
        } => {
            let icon = indent(*depth) + 8.0;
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
            let out = draw_named(app, frame, line, (key, false, text, ink), icon, &[]);
            draw_file_icon(frame, app, (icon + 1.5, cy), &name, line.clip);
            out
        }
        BranchRow::TreeNote { text, depth } => {
            let place = (band, 0, band.x);
            row_base(
                app, frame, line.lane, place, line.color, line.radii, line.clip,
            );
            let at = indent(*depth) + 8.0;
            ui_text_small(frame, app, at, band, text, p.text_dim, line.clip);
            BranchOut::NONE
        }
        BranchRow::Head | BranchRow::Create(_) | BranchRow::CurrentHead(_) => BranchOut::NONE,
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
    icon: f32,
    counts: &[Count],
) -> BranchOut {
    let ink = app.palette.text;
    draw_named(app, frame, line, (key, folder, text, ink), icon, counts)
}

/// 同 [`draw_ref_name`]，名字用 `ink` 的颜色（改动的文件按变化着色）。
fn draw_named(
    app: &App,
    frame: &mut Frame<'_>,
    line: &BranchLine<'_>,
    (key, folder, text, ink): (RowName, bool, (&str, Option<&str>), Color),
    icon: f32,
    counts: &[Count],
) -> BranchOut {
    let band = line.row;
    let left = icon + LABEL;
    let counts_w = match counts.is_empty() {
        true => 0.0,
        false => COUNT_GAP + track::width(frame, app.fonts.ui_small, counts),
    };
    let label = Label {
        key,
        folder,
        text,
        color: ink,
        span: (left, (band.right() - ROW_PAD - counts_w).max(left)),
        query: app.git.log.branch_filter.text(),
    };
    let edge = line.lane.spill.unwrap_or(band.right() - ROW_PAD);
    let lane = Lane {
        spill: (counts_w > 0.0)
            .then(|| (edge - counts_w).max(left))
            .or(line.lane.spill),
        ..*line.lane
    };
    let laid = lay_label(app, frame, &lane, (&label, band, line.hovered));
    // 分支树不画竖向缩进参考线（避免穿过左侧星标与造成视觉杂乱），仅靠缩进和折叠箭头表达层级。
    let place = (band, 0, laid.end + counts_w);
    let spill = row_base(
        app, frame, line.lane, place, line.color, line.radii, line.clip,
    );
    let clip = label_clip(&lane, line.clip);
    draw_laid(app, frame, (&label, &laid, band), line.color, clip);
    let at = (laid.end + COUNT_GAP, band);
    let clip = label_clip(line.lane, line.clip);
    track::draw(frame, app, at, counts, clip, |side| {
        track::ink(&app.palette, side)
    });
    BranchOut {
        spill,
        cut: laid.cut,
        star: None,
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
