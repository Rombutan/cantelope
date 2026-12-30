use super::Message;
mod lazy;
use crate::store;
use iced::{
    Element, Length, Padding,
    widget::{column, container, row, rule, space, stack, text, tooltip},
};
use lazy::{lazy_column, lazy_row};
use std::rc::Rc;

const CELL_W: f32 = 100.0;
const GAP: f32 = 10.0;
const COL_PITCH: f32 = CELL_W + GAP;
const ROW_PITCH: f32 = 16.0; // includes the gap between rows
const SCROLLBAR: f32 = 10.0; // must match BAR in lazy.rs

pub(super) struct TabularView {
    store: store::TableStore,
    theme: iced::Theme,
    x: f64, // horizontal scroll, shared by the header and every row
}

impl<'a> TabularView {
    pub fn new(store: store::TableStore, theme: iced::Theme) -> Self {
        Self {
            store,
            theme,
            x: 0.0,
        }
    }

    /// Call from `update` for `Message::TableScrolledX`.
    pub fn scrolled_x(&mut self, x: f64) {
        self.x = x;
    }

    pub fn view(&self) -> Element<'a, Message> {
        // The single source of column order
        let mut signals: Vec<(String, usize)> = self
            .store
            .signalmap
            .read()
            .iter()
            .map(|(name, &i)| (name.clone(), i))
            .collect();
        signals.sort_unstable_by_key(|&(_, i)| i);
        let signals = Rc::new(signals);

        let n_rows = self.store.read_columns().first().map_or(0, |c| c.len());
        let x = self.x;

        let names = signals.clone();
        let first_title = header_cell(names.first().map_or("", |n| n.0.as_str()));

        let titles = lazy_row(signals.len().saturating_sub(1), COL_PITCH, move |k| {
            header_cell(&names[k + 1].0)
        })
        .synced(x, Message::TableScrolledX);

        let header = container(row![first_title, titles].spacing(GAP))
            .height(ROW_PITCH + SCROLLBAR)
            // The extra right inset lines up with the rows, which sit beside a scrollbar
            .padding(Padding::ZERO.left(GAP).right(GAP + SCROLLBAR));

        let sig = signals.clone();
        let store = self.store.clone_ref();
        let values = lazy_column(n_rows, ROW_PITCH, move |r| {
            let (store, signals) = (store.clone_ref(), signals.clone());

            // Pinned first column: outside the horizontal scroller
            let first = signals
                .first()
                .and_then(|s| store.read_columns().get(s.1).and_then(|c| cell_text(c, r)));

            // Everything else scrolls horizontally
            let cells = lazy_row(signals.len().saturating_sub(1), COL_PITCH, move |k| {
                let value = store
                    .read_columns()
                    .get(signals[k + 1].1)
                    .and_then(|c| cell_text(c, r));
                value_cell(value.unwrap_or_default())
            })
            .synced(x, Message::TableScrolledX)
            .scrollbar(false);

            column![
                row![value_cell(first.unwrap_or_default()), cells].spacing(GAP),
                rule::horizontal(1),
            ]
            .padding([0.0, GAP])
            .into()
        });

        let table = column![header, rule::horizontal(2), values].spacing(GAP);

        let rules = row![
            space().width(GAP),
            // left edge of the frozen column
            container(rule::vertical(1)).width(COL_PITCH),
            // one per scrolling column, only the visible ones
            lazy_row(sig.len(), COL_PITCH, |_| rule::vertical(1).into())
                .synced(x, Message::TableScrolledX)
                .scrollbar(false),
        ]
        .height(Length::Fill)
        .padding(Padding::ZERO.right(GAP + SCROLLBAR));

        stack![rules, table].into()
    }
}

fn header_cell<'a>(name: &str) -> Element<'a, Message> {
    // Rough estimate of 7px per character at size 11
    let max = (CELL_W / 7.0) as usize;
    let short = keep_end(name, max);
    let truncated = short != name;

    let label = text(name.to_string())
        .width(CELL_W)
        .wrapping(text::Wrapping::WordOrGlyph)
        .size(11);

    if truncated {
        tooltip(
            label,
            container(text(name.to_string()).size(11))
                .padding(4)
                .style(container::rounded_box),
            tooltip::Position::Bottom,
        )
        .snap_within_viewport(true)
        .into()
    } else {
        label.into()
    }
}

fn value_cell<'a>(value: String) -> Element<'a, Message> {
    text(value)
        .width(CELL_W)
        .size(11)
        .wrapping(text::Wrapping::None)
        .into()
}

fn cell_text(col: &store::GenericColumn, row: usize) -> Option<String> {
    let (v, valid) = col.value_at_f64(row)?;
    valid.then(|| {
        let mut s = v.to_string();
        s.truncate(8);
        s
    })
}

fn keep_end(name: &str, max: usize) -> String {
    let len = name.chars().count();
    if len <= max {
        return name.to_owned();
    }
    let tail: String = name.chars().skip(len + 1 - max).collect();
    format!("…{tail}")
}
