//! Collapsible signal sidebar for the Plot tab.
//!
//! Lists every signal in the store's `signalmap`. Each signal expands into a
//! dropdown of checkboxes, one per plot, plus a "New plot" entry. Toggling a
//! checkbox only edits `Args::plots`; the charts are rebuilt from `args.plots`
//! every frame, so no access to the chart widgets is needed.

use std::collections::HashSet;

use iced::widget::{button, checkbox, column, container, scrollable, text, text_input};
use iced::{Element, Length};

use crate::args::Args;

const SIDEBAR_WIDTH: f32 = 260.0;

#[derive(Debug, Clone)]
pub enum SidebarMessage {
    /// Collapse / expand the whole sidebar.
    ToggleOpen,
    /// Search box text changed.
    Filter(String),
    /// Open / close one signal's dropdown.
    ToggleExpanded(String),
    /// Add (`on`) or remove (`!on`) a signal from plot number `plot`.
    SetInPlot {
        signal: String,
        plot: usize,
        on: bool,
    },
    /// Start a new plot containing just this signal.
    AddToNewPlot(String),
}

pub struct SignalSidebar {
    open: bool,
    filter: String,
    expanded: HashSet<String>,
}

impl SignalSidebar {
    pub fn new() -> Self {
        Self {
            open: true,
            filter: String::new(),
            expanded: HashSet::new(),
        }
    }

    /// Applies a sidebar message. The only thing it edits outside itself is `args.plots`.
    pub fn update(&mut self, message: SidebarMessage, args: &mut Args) {
        match message {
            SidebarMessage::ToggleOpen => self.open = !self.open,
            SidebarMessage::Filter(f) => self.filter = f,
            SidebarMessage::ToggleExpanded(name) => {
                if !self.expanded.remove(&name) {
                    self.expanded.insert(name);
                }
            }
            SidebarMessage::SetInPlot { signal, plot, on } => {
                if on {
                    if let Some(p) = args.plots.get_mut(plot) {
                        if !p.contains(&signal) {
                            p.push(signal);
                        }
                    }
                } else {
                    if let Some(p) = args.plots.get_mut(plot) {
                        p.retain(|s| *s != signal);
                    }
                    // An empty chart has nothing to scale its axes to, so drop it.
                    args.plots.retain(|p| !p.is_empty());
                }
            }
            SidebarMessage::AddToNewPlot(signal) => args.plots.push(vec![signal]),
        }
    }

    /// Expand / collapse button, meant to live in the top header bar.
    pub fn toggle_button(&self) -> Element<'static, SidebarMessage> {
        button(text(if self.open { "«" } else { "»" }))
            .on_press(SidebarMessage::ToggleOpen)
            .into()
    }

    /// `signals` is the (sorted) list of names from the signalmap,
    /// `plots` is the current `args.plots`.
    pub fn view<'a>(
        &'a self,
        signals: &[String],
        plots: &[Vec<String>],
    ) -> Element<'a, SidebarMessage> {
        if !self.open {
            // Fully collapsed: takes no horizontal room.
            return column![].width(Length::Shrink).into();
        }

        let header = text("Signals").size(16);

        let filter = text_input("Filter...", &self.filter)
            .on_input(SidebarMessage::Filter)
            .size(12);

        // Each whitespace-separated word is searched individually. A signal's score is
        // how many of the words it contains; signals matching none are hidden, and the
        // rest are ranked by score (ties keep the incoming alphabetical order).
        let words: Vec<String> = self
            .filter
            .split_whitespace()
            .map(|w| w.to_lowercase())
            .collect();

        let mut matches: Vec<(usize, &String)> = signals
            .iter()
            .map(|n| {
                let lower = n.to_lowercase();
                (words.iter().filter(|w| lower.contains(w.as_str())).count(), n)
            })
            .filter(|(score, _)| words.is_empty() || *score > 0)
            .collect();
        matches.sort_by(|a, b| b.0.cmp(&a.0)); // stable sort

        let mut list = column![].spacing(2);

        for (_, name) in matches {
            let is_open = self.expanded.contains(name);
            let used_in = plots.iter().filter(|p| p.contains(name)).count();

            let mut label = format!("{} {}", if is_open { "▾" } else { "▸" }, name);
            if used_in > 0 {
                label.push_str(&format!("  ({})", used_in));
            }

            list = list.push(
                button(text(label).size(12))
                    .width(Length::Fill)
                    .style(button::text)
                    .on_press(SidebarMessage::ToggleExpanded(name.clone())),
            );

            if is_open {
                let mut dropdown = column![].spacing(4).padding([2, 0]);

                for (i, plot) in plots.iter().enumerate() {
                    let signal = name.clone();
                    dropdown = dropdown.push(
                        checkbox(plot.contains(name))
                            .label(format!("Plot {}", i + 1))
                            .size(14)
                            .text_size(12)
                            .on_toggle(move |on| SidebarMessage::SetInPlot {
                                signal: signal.clone(),
                                plot: i,
                                on,
                            }),
                    );
                }

                dropdown = dropdown.push(
                    button(text("+ New plot").size(12))
                        .padding(2)
                        .style(button::text)
                        .on_press(SidebarMessage::AddToNewPlot(name.clone())),
                );

                list = list.push(container(dropdown).padding(iced::Padding {
                    left: 20.0,
                    ..iced::Padding::ZERO
                }));
            }
        }

        container(
            column![header, filter, scrollable(list).height(Length::Fill)]
                .spacing(8)
                .width(Length::Fill),
        )
        .padding(5)
        .width(Length::Fixed(SIDEBAR_WIDTH))
        .height(Length::Fill)
        .into()
    }
}
