//! The tiled panes with their borders, titles and close buttons.

use hefest_core::{AppState, PaneId};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Padding, Paragraph, Widget};

use crate::pane::{Panes, RenderCtx};
use crate::theme::{Glyphs, Theme};

use super::{PaneRects, fit, to_core, to_ui};

pub(super) fn render_panes(
    buf: &mut Buffer,
    body: Rect,
    state: &AppState,
    panes: &mut Panes,
    theme: &Theme,
    glyphs: &Glyphs,
) -> (PaneRects, PaneRects) {
    let tab = state.tab();
    let mut close_buttons = Vec::new();
    let rects: Vec<(PaneId, Rect)> = if tab.zoomed {
        vec![(tab.focused, body)]
    } else {
        tab.root
            .rects(to_core(body))
            .into_iter()
            .map(|(id, r)| (id, to_ui(r)))
            .collect()
    };

    let numbered = rects.len() > 1;
    for (n, (id, rect)) in rects.iter().enumerate() {
        let focused = *id == tab.focused;
        let Some(pane) = panes.get_mut(*id) else {
            Paragraph::new(format!("missing pane {}", id.0)).render(*rect, buf);
            continue;
        };
        let moving = focused && state.mode == hefest_core::Mode::MovePane;
        let (set, border_style, title_style) = if focused {
            (
                glyphs.border_focused,
                Style::new().fg(if moving {
                    theme.warn
                } else {
                    theme.border_focused
                }),
                theme.heading(),
            )
        } else {
            (glyphs.border, Style::new().fg(theme.border), theme.dimmed())
        };
        let has_button = rect.width >= 16;
        // The title must end before the close button (or the corner).
        let number = if numbered {
            format!(" {}", n + 1)
        } else {
            String::new()
        };
        let room = usize::from(rect.width)
            .saturating_sub(if has_button { 6 } else { 2 })
            .saturating_sub(number.chars().count() + 2);
        // Agents: their name and what they are doing, from the state.
        let title = match state.agents.get(id) {
            Some(a) => {
                let mut t = format!(
                    "{} {} {} {}",
                    a.status.mark(glyphs.unicode),
                    a.name,
                    glyphs.dot,
                    a.status.label()
                );
                if !a.detail.is_empty() && a.status != hefest_core::AgentStatus::Done {
                    t.push_str(&format!(": {}", a.detail));
                }
                t
            }
            None => pane.title(),
        };
        let title = fit(&title, room, glyphs.ellipsis);
        let mut block = Block::bordered()
            .padding(Padding::horizontal(1))
            .border_set(set)
            .border_style(border_style)
            .title(Line::from(vec![
                // The number is the alt+<n> shortcut that focuses this pane.
                Span::styled(number, theme.key_hint()),
                Span::styled(format!(" {title} "), title_style),
            ]));
        if focused && tab.zoomed {
            block = block.title(
                // Trailing room for the close button drawn over the border below.
                Line::styled(format!(" {} zoom    ", glyphs.zoom), theme.key_hint())
                    .right_aligned(),
            );
        }
        let inner = block.inner(*rect);
        block.render(*rect, buf);
        // A close button at the right end of the title bar, where the mouse expects one.
        if has_button {
            let button = Rect::new(rect.right() - 5, rect.y, 3, 1);
            let label = if glyphs.unicode { " × " } else { " x " };
            buf.set_string(button.x, button.y, label, border_style);
            buf.set_string(rect.right() - 2, rect.y, set.horizontal_top, border_style);
            close_buttons.push((*id, button));
        }
        let ctx = RenderCtx {
            focused,
            theme,
            glyphs,
            state,
        };
        if inner.width > 0 && inner.height > 0 {
            pane.render(inner, buf, &ctx);
        }
    }
    (rects, close_buttons)
}
