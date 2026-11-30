//! Rendering (ratatui buffer drawing, one frame per tick).

use ratatui::buffer::Buffer;
use ratatui::style::Style;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use super::{App, ITEMS_START};
use crate::config;
use crate::theme::Theme;

/// Column where item text starts (outer padding 1 + inner padding 2).
const TEXT_X: usize = 3;

pub fn lines_per_item() -> usize {
    if config::get().enable_description {
        3
    } else {
        2
    }
}

fn put(buf: &mut Buffer, x: usize, y: usize, s: &str, style: Style) {
    buf.set_string(x as u16, y as u16, s, style);
}

fn putn(buf: &mut Buffer, x: usize, y: usize, s: &str, w: usize, style: Style) {
    buf.set_stringn(x as u16, y as u16, s, w, style);
}

/// Draw `key desc` pairs separated by ` • `.
fn help_pairs(buf: &mut Buffer, x: usize, y: usize, w: usize, pairs: &[(&str, &str)], theme: &Theme) {
    let mut col = x;
    for (i, (label, desc)) in pairs.iter().enumerate() {
        if i > 0 {
            putn(buf, col, y, " • ", w.saturating_sub(col), Style::new().fg(theme.divider_dot));
            col += 3;
        }
        putn(buf, col, y, label, w.saturating_sub(col), Style::new().fg(theme.help_key));
        col += label.width();
        putn(buf, col, y, " ", w.saturating_sub(col), Style::default());
        col += 1;
        putn(buf, col, y, desc, w.saturating_sub(col), Style::new().fg(theme.help_desc));
        col += desc.width();
    }
}

fn title_row(buf: &mut Buffer, w: usize, y: usize, title: &str, theme: &Theme) {
    let x = (w as usize).saturating_sub(title.width()) / 2;
    let style = Style::new().fg(theme.title_fore).bg(theme.title_back);
    buf.set_style(ratatui::layout::Rect::new(0, y as u16, w as u16, 1), style);
    put(buf, x, y, title, style);
}

pub fn draw(f: &mut Frame, app: &App, theme: &Theme) {
    let (w, h) = (f.area().width as usize, f.area().height as usize);
    if w == 0 || h == 0 {
        return;
    }
    let buf = f.buffer_mut();
    if app.preview_open {
        draw_preview(buf, w as usize, h as usize, app, theme);
    } else if app.mode == super::Mode::Confirmation {
        draw_confirmation(buf, w as usize, h as usize, app, theme);
    } else {
        draw_main(buf, w as usize, h as usize, app, theme);
    }
}

/// Row the item list ends at (exclusive): the status block + pad from below.
fn status_row_of(h: usize, full_help: bool) -> usize {
    let help_rows = if full_help { 6 } else { 1 };
    h.saturating_sub(3 + help_rows + 2)
}

fn draw_main(buf: &mut Buffer, w: usize, h: usize, app: &App, theme: &Theme) {
    // Row 2: centered title on a full-width background.
    let title = if app.pinned_view {
        " Pinned Clipboard History "
    } else {
        " Clipboard History "
    };
    title_row(buf, w, 2, title, theme);

    // Row 3: filter input line (visible while filtering or filter applied).
    if app.filtering || app.filter_active {
        let term = if app.filtering {
            &app.filter_query
        } else {
            &app.filter_term
        };
        let prompt = "filter: ";
        putn(buf, 0, 3, prompt, w, Style::new().fg(theme.filter_prompt));
        let tx = prompt.width();
        putn(buf, tx, 3, term, w.saturating_sub(tx), Style::new().fg(theme.filter_text));
        if app.filtering {
            putn(
                buf,
                tx + term.width(),
                3,
                " ",
                1,
                Style::new().fg(theme.filter_cursor),
            );
        }
    }

    // Items (rows ITEMS_START .. status_row - 1), windowed by page.
    let per = lines_per_item();
    let n = app.items.len();
    let status_row = status_row_of(h, app.full_help);
    let items_end = status_row.saturating_sub(1);
    let visible = items_end.saturating_sub(ITEMS_START) / per;
    let start = if n == 0 {
        0
    } else {
        let page_start = (app.cursor / 3) * 3;
        let max_start = if visible == 0 { 0 } else { n.saturating_sub(visible.min(n)) };
        page_start.min(max_start)
    };
    let filtered = app.filtering || app.filter_active;
    let term = if app.filtering {
        app.filter_query.to_lowercase()
    } else {
        app.filter_term.to_lowercase()
    };
    for (row, entry) in app.items.iter().skip(start).take(visible).enumerate() {
        let i = start + row;
        let base = ITEMS_START + row * per;
        let (tf, df) = if filtered {
            if !term.is_empty() && entry.title_full.to_lowercase().contains(&term) {
                (theme.selected_title, theme.selected_desc)
            } else {
                (theme.dimmed_title, theme.dimmed_desc)
            }
        } else if i == app.cursor || entry.selected {
            (theme.selected_title, theme.selected_desc)
        } else {
            (theme.normal_title, theme.normal_desc)
        };
        if i == app.cursor {
            putn(buf, 1, base, "│", 1, Style::new().fg(theme.selected_desc_border));
        }
        let pin = if entry.pinned {
            format!(" {}", config::get().icons.pin)
        } else {
            String::new()
        };
        if config::get().enable_description {
            putn(buf, TEXT_X, base, &entry.title, w - TEXT_X, Style::new().fg(tf));
            let desc = format!("Date copied: {}", entry.timestamp);
            putn(buf, TEXT_X, base + 1, &desc, w - TEXT_X, Style::new().fg(df));
            let dx = TEXT_X + desc.width();
            putn(buf, dx, base + 1, &pin, w - dx, Style::new().fg(theme.pin_indicator));
        } else {
            let t = if entry.pinned {
                format!("{}{}", entry.title, pin)
            } else {
                entry.title.clone()
            };
            putn(buf, TEXT_X, base, &t, w - TEXT_X, Style::new().fg(tf));
        }
    }

    // Bottom block: status line, pagination dots, help, blank pad.
    let status_fg = if !app.status.is_empty() {
        theme.status_msg
    } else if app.filtering || app.filter_active {
        theme.filter_info
    } else {
        theme.title_info
    };
    let status_text = if !app.status.is_empty() {
        app.status.clone()
    } else if app.filtering || app.filter_active {
        format!("{n} filtered items")
    } else if n == 0 {
        "No items".to_string()
    } else {
        format!("{n} items")
    };
    putn(buf, 0, status_row, &status_text, w, Style::new().fg(status_fg));

    // Pagination (3 items per page).
    if n > 0 {
        let total_pages = (n + 2) / 3;
        let page = app.cursor / 3 + 1;
        let label = format!("{page}/{total_pages} ");
        putn(buf, TEXT_X, status_row + 1, &label, w - TEXT_X, Style::new().fg(theme.title_info));
        let mut col = TEXT_X + label.width();
        for p in 1..=total_pages {
            let fg = if p == page {
                theme.page_active_dot
            } else {
                theme.page_inactive_dot
            };
            putn(buf, col, status_row + 1, "•", 1, Style::new().fg(fg));
            col += 1;
        }
    }

    // Help line(s).
    let k = &app.keys;
    let help_y = status_row + 2;
    if app.full_help {
        let groups: Vec<Vec<(String, String)>> = vec![
            vec![
                (k.up.label.clone(), k.up.desc.clone()),
                (k.down.label.clone(), k.down.desc.clone()),
                (k.home.label.clone(), k.home.desc.clone()),
                (k.end.label.clone(), k.end.desc.clone()),
            ],
            vec![
                (k.choose.label.clone(), k.choose.desc.clone()),
                (k.remove.label.clone(), k.remove.desc.clone()),
                (k.clear_all.label.clone(), k.clear_all.desc.clone()),
            ],
            vec![
                (k.toggle_pin.label.clone(), k.toggle_pin.desc.clone()),
                (k.toggle_pinned.label.clone(), k.toggle_pinned.desc.clone()),
            ],
            vec![
                (k.select_down.label.clone(), k.select_down.desc.clone()),
                (k.select_up.label.clone(), k.select_up.desc.clone()),
                (k.select_single.label.clone(), k.select_single.desc.clone()),
                (k.clear_selected.label.clone(), k.clear_selected.desc.clone()),
            ],
            vec![
                (k.preview.label.clone(), k.preview.desc.clone()),
                (k.yank_filter.label.clone(), k.yank_filter.desc.clone()),
            ],
            vec![
                (k.filter.label.clone(), k.filter.desc.clone()),
                (k.quit.label.clone(), k.quit.desc.clone()),
                (k.force_quit.label.clone(), k.force_quit.desc.clone()),
            ],
        ];
        for (i, group) in groups.iter().enumerate() {
            let pairs: Vec<(String, String)> = group.iter().take_while(|p| !p.0.is_empty()).cloned().collect();
            let refs: Vec<(&str, &str)> = pairs.iter().map(|p| (p.0.as_str(), p.1.as_str())).collect();
            let _ = help_pairs(buf, 0, help_y + i, w, &refs, theme);
        }
    } else {
        let pairs: Vec<(String, String)> = [
            &k.choose, &k.remove, &k.toggle_pin, &k.toggle_pinned, &k.more,
        ]
        .iter()
        .map(|b| (b.label.clone(), b.desc.clone()))
        .collect();
        let refs: Vec<(&str, &str)> = pairs.iter().map(|p| (p.0.as_str(), p.1.as_str())).collect();
        let _ = help_pairs(buf, 0, help_y, w, &refs, theme);
    }
}

fn draw_confirmation(buf: &mut Buffer, w: usize, h: usize, app: &App, theme: &Theme) {
    let (title, yes_desc) = if app.confirm_all {
        (" Delete all history? ", "delete everything")
    } else {
        (" Delete pinned item(s)? ", "delete the item(s)")
    };
    title_row(buf, w, 2, title, theme);
    let items = [("No", "go back"), ("Yes", yes_desc)];
    for (i, (title, desc)) in items.iter().enumerate() {
        let base = ITEMS_START + i * 3;
        let (tf, df) = if i == app.confirm_index {
            (theme.selected_title, theme.selected_desc)
        } else {
            (theme.normal_title, theme.normal_desc)
        };
        if i == app.confirm_index {
            putn(buf, 1, base, "│", 1, Style::new().fg(theme.selected_desc_border));
        }
        putn(buf, TEXT_X, base, title, w - TEXT_X, Style::new().fg(tf));
        putn(buf, TEXT_X, base + 1, desc, w - TEXT_X, Style::new().fg(df));
    }
    let k = &app.keys;
    let pairs: Vec<(String, String)> = [
        (k.up.label.clone(), "up".into()),
        (k.down.label.clone(), "down".into()),
        (k.choose.label.clone(), "choose".into()),
        (k.quit.label.clone(), "back".into()),
    ]
    .iter()
    .cloned()
    .collect();
    let refs: Vec<(&str, &str)> = pairs.iter().map(|p| (p.0.as_str(), p.1.as_str())).collect();
    let help_y = status_row_of(h, false) + 2;
    let _ = help_pairs(buf, 0, help_y, w, &refs, theme);
}

/// Three-row rounded box with a `middle` line, left/right border chars set.
fn border_box(
    buf: &mut Buffer,
    w: usize,
    y: usize,
    middle: &str,
    left: char,
    right: char,
    theme: &Theme,
) {
    let style = Style::new().fg(theme.preview_border);
    putn(buf, 0, y, "╭", w, style);
    putn(buf, 1, y, &"─".repeat(w.saturating_sub(2)), w - 2, style);
    putn(buf, w - 1, y, "╮", 1, style);
    putn(buf, 0, y + 1, &left.to_string(), w, style);
    let inner = w.saturating_sub(2);
    let off = inner.saturating_sub(middle.width()) / 2;
    putn(buf, 1 + off, y + 1, middle, inner.saturating_sub(off), style);
    putn(buf, w - 1, y + 1, &right.to_string(), 1, style);
    putn(buf, 0, y + 2, "╰", w, style);
    putn(buf, 1, y + 2, &"─".repeat(w.saturating_sub(2)), w - 2, style);
    putn(buf, w - 1, y + 2, "╯", 1, style);
}

fn draw_preview(buf: &mut Buffer, w: usize, h: usize, app: &App, theme: &Theme) {
    border_box(buf, w, 3, "Preview", '│', '├', theme);
    let vh = h.saturating_sub(14).max(1);
    let lines = app.preview_lines.len();
    let max_top = lines.saturating_sub(vh);
    let top = app.preview_top.min(max_top);
    for (i, line) in app.preview_lines.iter().skip(top).take(vh).enumerate() {
        putn(buf, 0, 7 + i, line, w, Style::new().fg(theme.previewed_text));
    }
    let percent = if lines <= vh {
        100
    } else {
        top * 100 / (lines - vh)
    };
    border_box(buf, w, h - 6, &format!("{percent}%"), '┤', '│', theme);
    let k = &app.keys;
    let pairs: Vec<(String, String)> = [
        &k.up,
        &k.down,
        &k.next_page,
        &k.prev_page,
        &k.choose,
    ]
    .iter()
    .map(|b| (b.label.clone(), b.desc.clone()))
    .collect();
    let refs: Vec<(&str, &str)> = pairs.iter().map(|p| (p.0.as_str(), p.1.as_str())).collect();
    let _ = help_pairs(buf, 0, h - 2, w, &refs, theme);
}