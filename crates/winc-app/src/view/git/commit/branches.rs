//! 分支一组的绘制：提交视图最下面，标题行下面是分支树（与日志的分支面板相同的各行）。

use super::*;
use crate::view::git::log::draw_tree_rows;

/// 绘制分支一组：上沿一条分隔线，标题是箭头、「分支」和本地分支数，展开时下面是分支树。
pub(super) fn draw_branches(
    app: &App,
    frame: &mut Frame<'_>,
    parts: &CommitParts,
    hits: &mut Vec<(Rect, CommitTarget)>,
) {
    let Some(area) = parts.branches else {
        return;
    };
    let p = &*app.palette;
    let clip = app.layout.sidebar.intersect(area);
    // 上沿可以上下拖动改高度；悬停、拖动时换成较粗的强调色线条，与日志里的分隔线相同。
    let resizing = app.commit_branches_resizing();
    let edge_hovered = app.pointer.hover == Hover::Commit(CommitTarget::BranchesEdge);
    let (line, ink) = match resizing || edge_hovered {
        true => (Rect::new(area.x, area.y - 0.5, area.w, 2.0), p.accent),
        false => (Rect::new(area.x, area.y, area.w, 1.0), p.separator),
    };
    frame.rect_clipped(line, 0.0, ink, app.layout.sidebar);
    // 命中范围向上下各扩展 3 逻辑像素，排在最前面，先于标题行和上面的提交卡片判定。
    let edge = Rect::new(area.x, area.y - 3.0, area.w, 6.0).intersect(app.layout.sidebar);
    hits.insert(0, (edge, CommitTarget::BranchesEdge));
    let size = app.fonts.ui_small;
    let y = area.y + crate::app::DRAWER_TOP;
    let head = Rect::new(area.x + 8.0, y, area.w - 16.0, COMMIT_ROW);
    if app.pointer.hover == Hover::Commit(CommitTarget::Branches) {
        let shade = Rect::new(head.x, head.y + 1.0, head.w, head.h - 2.0);
        frame.rect_clipped(shade, RADIUS_ROW, p.hover, clip);
    }
    let cy = head.y + head.h / 2.0;
    let open = !app.git.commit.branches_folded;
    let turned = f32::from(u8::from(open)) * FRAC_PI_2;
    icons::chevron_turned(frame, (head.x + ARROW, cy), 6.0, turned, p.text_dim, clip);
    let title = t!("git-branch-group");
    label(
        frame,
        app,
        size,
        (head.x + STASH_TITLE, head),
        title,
        p.text_muted,
        clip,
    );
    let locals = app.git.branches.iter().filter(|b| !b.remote).count();
    draw_count_pill(app, frame, head, &locals.to_string(), clip);
    hits.push((head, CommitTarget::Branches));
    let Some(rows) = app.sidebar_branch_rows_area() else {
        return;
    };
    let rows = rows.intersect(app.layout.sidebar);
    let hovered = match app.pointer.hover {
        Hover::Commit(CommitTarget::BranchRow(i)) => Some(i),
        _ => None,
    };
    let top = rows.y - drawn_scroll(app.git.commit.branches_scroll);
    for (band, i) in draw_tree_rows(app, frame, rows, top, hovered) {
        hits.push((band, CommitTarget::BranchRow(i)));
    }
}
