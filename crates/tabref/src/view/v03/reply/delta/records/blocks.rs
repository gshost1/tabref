use tabref_core::contract::{Block, BlockKind};

use super::super::super::super::body::Layout;
use super::super::super::super::lines::PACK_MAX;
use super::super::super::super::tokens::ControlOptions;
use super::super::super::super::view::{RenderSite, RowWindow, ViewOptions, fit};
use super::{Kind, Line, RecordContext, block_name, modal};

impl RecordContext<'_> {
    pub(super) fn added_block(&mut self, block: &Block) -> Option<Line> {
        let modal = modal(block);
        let anonymous =
            block.kind == BlockKind::Generic && block.label.as_deref().is_none_or(str::is_empty);
        let mut first = if anonymous {
            String::new()
        } else {
            let prefix = if modal { "opened " } else { "+ " };
            format!("{prefix}{}:", block_name(block))
        };
        let options = ViewOptions {
            full: modal,
            rows: modal.then_some(RowWindow {
                first: 1,
                last: None,
            }),
            ..ViewOptions::default()
        };
        let mut layout = Layout::new(&options);
        layout.children(block, usize::from(!anonymous));
        let mut numbers = self.refs.numbering();
        let site = RenderSite {
            url: &self.model.url,
            options: if modal {
                ControlOptions::Full
            } else {
                ControlOptions::Omit
            },
        };
        let fitted = fit(
            &layout.lines,
            &mut numbers,
            &site,
            if modal { usize::MAX } else { 12_000 },
            "tabref see --all",
        );
        numbers.finish();
        let mut row_ids = if anonymous {
            vec![]
        } else {
            vec![vec![block.id]]
        };
        let inline = !modal
            && !anonymous
            && matches!(fitted.lines.as_slice(), [line] if
            first.chars().count() + 1 + line.text.trim_start().chars().count() <= PACK_MAX);
        for line in fitted.lines {
            if anonymous {
                if !first.is_empty() {
                    first.push('\n');
                }
                first.push_str("+ ");
                first.push_str(&line.text);
            } else if inline {
                first.push(' ');
                first.push_str(line.text.trim_start());
                row_ids[0].extend(line.printed());
                continue;
            } else {
                first.push('\n');
                first.push_str(&line.text);
            }
            row_ids.push(line.printed().collect());
        }
        if first.is_empty() {
            return None;
        }
        let mut line = if modal {
            Line::uncapped(first, row_ids.into_iter().flatten().collect())
        } else {
            Line {
                row_ids,
                ..Line::change(first, vec![], 1, Kind::Added)
            }
        };
        line.has_header_row = !anonymous && !inline;
        Some(line)
    }
}
