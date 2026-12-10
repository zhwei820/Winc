//! 正文中时间戳的悬停卡片。

use super::*;
use crate::app::lsp::tip::TipCard;

/// 没有语言服务器的文档中，停在时间戳上满停留时间后，在鼠标所指的字符处显示可选择的卡片；
/// 指针移入卡片时卡片保持显示，离开时间戳和卡片后收起。
#[test]
fn timestamp_card_opens_at_the_pointer_and_holds_while_pointer_is_inside() {
    let dir = sample_folder("timestamp-card");
    let path = dir.join("log.txt");
    std::fs::write(&path, "at 1796889600123 done\n\nend\n").unwrap();
    let mut app = app_with(&path, false);
    app.focus = Focus::Editor;
    app.pointer.cursor_inside = true;
    paint(&mut app);

    let pointed = 3 + 8;
    let (x, y) = app.anchor_point(pointed).unwrap();
    let (x, y) = (x + app.metrics.cell / 2.0, y + app.fonts.line_height / 2.0);
    app.on_mouse_move(x, y);
    assert!(matches!(app.pointer.hover, Hover::Timestamp(3)));
    let now = Instant::now();
    app.lsp_feature_tick(now);
    app.lsp_feature_tick(now + Duration::from_secs(1));
    let (at, lines) = app.lsp_hover_card().expect("时间戳的卡片");
    assert_eq!(at, pointed);
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(texts.len(), 2);
    assert!(texts[0].ends_with("2026-12-10 08:00:00.123"), "{texts:?}");
    paint(&mut app);
    assert!(app.hits.lsp_card.is_some());

    // 指针移入卡片：卡片保持显示。
    let card = app.hits.lsp_card.unwrap();
    app.on_mouse_move(card.x + 4.0, card.y + card.h / 2.0);
    assert!(app.lsp_tip_holds(TipCard::Hover));
    app.lsp_feature_tick(Instant::now());
    assert!(app.lsp_hover_card().is_some());

    // 指针移到别的行：卡片收起。
    let (x, y) = app
        .anchor_point(app.editor.active().unwrap().text().line_start(3))
        .unwrap();
    app.on_mouse_move(x + 1.0, y + app.fonts.line_height / 2.0);
    app.lsp_feature_tick(Instant::now());
    assert!(app.lsp_hover_card().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
