//! Collapsible signal sidebar for the Plot tab.
//!
//! Lists every signal in the store's `signalmap`. Each signal expands into a
//! dropdown of checkboxes, one per plot, plus a "New plot" entry. Toggling a
//! checkbox only edits `Args::plots`; the charts are rebuilt from `args.plots`
//! every frame, so no access to the chart widgets is needed.

use std::collections::{HashMap, HashSet};

use iced::widget::{button, checkbox, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

use crate::args::Args;

const SIDEBAR_WIDTH: f32 = 280.0;
const MAX_EXTRA_ROWS: usize = 30; // unselected search hits shown inside an Existing dropdown

type Regren = (String, bool, f64);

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
    /// Add / remove a regren entry for a signal.
    SetRegren { signal: String, on: bool },
    /// Compare-value text box edited. Applied once it parses as a number.
    RegrenThreshold { signal: String, text: String },
    /// Polarity checkbox: true is `>`, false is `<`.
    RegrenGreater { signal: String, greater: bool },
    /// Open / close the top-level "Existing" section.
    ToggleExisting,
    /// Open / close one chart inside "Existing".
    ToggleExistingPlot(usize),
    /// Open / close the regrens group inside "Existing".
    ToggleExistingRegrens,
}

pub struct SignalSidebar {
    open: bool,
    filter: String,
    expanded: HashSet<String>,
    existing_open: bool,
    existing_plots: HashSet<usize>,
    existing_regrens: bool,
    // Raw text of each compare-value box, so partial input like "1." survives.
    regren_text: HashMap<String, String>,
}

impl SignalSidebar {
    pub fn new() -> Self {
        Self {
            open: true,
            filter: String::new(),
            expanded: HashSet::new(),
            existing_open: false,
            existing_plots: HashSet::new(),
            existing_regrens: false,
            regren_text: HashMap::new(),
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
                    let before = args.plots.len();
                    args.plots.retain(|p| !p.is_empty());
                    if args.plots.len() != before {
                        // Plot numbers shifted, so remembered open states no longer line up.
                        self.existing_plots.clear();
                    }
                }
            }
            SidebarMessage::AddToNewPlot(signal) => args.plots.push(vec![signal]),
            SidebarMessage::SetRegren { signal, on } => {
                if on {
                    if !args.regrens.iter().any(|r| r.0 == signal) {
                        args.regrens.push((signal, true, 0.0));
                    }
                } else {
                    args.regrens.retain(|r| r.0 != signal);
                    self.regren_text.remove(&signal);
                }
            }
            SidebarMessage::RegrenThreshold { signal, text } => {
                if let Ok(v) = text.trim().parse::<f64>() {
                    if let Some(r) = args.regrens.iter_mut().find(|r| r.0 == signal) {
                        r.2 = v;
                    }
                }
                self.regren_text.insert(signal, text);
            }
            SidebarMessage::RegrenGreater { signal, greater } => {
                if let Some(r) = args.regrens.iter_mut().find(|r| r.0 == signal) {
                    r.1 = greater;
                }
            }
            SidebarMessage::ToggleExisting => self.existing_open = !self.existing_open,
            SidebarMessage::ToggleExistingPlot(i) => {
                if !self.existing_plots.remove(&i) {
                    self.existing_plots.insert(i);
                }
            }
            SidebarMessage::ToggleExistingRegrens => self.existing_regrens = !self.existing_regrens,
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
        regrens: &[Regren],
    ) -> Element<'a, SidebarMessage> {
        if !self.open {
            // Fully collapsed: takes no horizontal room.
            return column![].width(Length::Shrink).into();
        }

        let header = text("Signals").size(16);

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
                (
                    words.iter().filter(|w| lower.contains(w.as_str())).count(),
                    n,
                )
            })
            .filter(|(score, _)| words.is_empty() || *score > 0)
            .collect();
        matches.sort_by(|a, b| b.0.cmp(&a.0)); // stable sort

        let existing = self.existing_view(plots, regrens, &matches);

        let filter = text_input("Filter...", &self.filter)
            .on_input(SidebarMessage::Filter)
            .size(12);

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

                let has_regren = regrens.iter().any(|r| r.0 == *name);
                let regren_signal = name.clone();
                dropdown = dropdown.push(
                    checkbox(has_regren)
                        .label("Regren")
                        .size(14)
                        .text_size(12)
                        .on_toggle(move |on| SidebarMessage::SetRegren {
                            signal: regren_signal.clone(),
                            on,
                        }),
                );
                if has_regren {
                    dropdown = dropdown.push(
                        container(regren_fields(name, regrens, &self.regren_text)).padding(
                            iced::Padding {
                                left: 20.0,
                                ..iced::Padding::ZERO
                            },
                        ),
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
            column![
                header,
                container(scrollable(existing)).max_height(280),
                filter,
                scrollable(list).height(Length::Fill)
            ]
            .spacing(8)
            .width(Length::Fill),
        )
        .padding(5)
        .width(Length::Fixed(SIDEBAR_WIDTH))
        .height(Length::Fill)
        .into()
    }
    /// The "Existing" section: every chart, and the regrens, as dropdowns showing what is
    /// currently selected. While the filter box has text, matching signals that are not yet
    /// selected are listed too so they can be ticked from that chart's point of view.
    fn existing_view(
        &self,
        plots: &[Vec<String>],
        regrens: &[Regren],
        matches: &[(usize, &String)],
    ) -> Element<'static, SidebarMessage> {
        let searching = !self.filter.trim().is_empty();
        let arrow = |open: bool| if open { "▾" } else { "▸" };

        let mut col = column![
            button(text(format!("{} Existing", arrow(self.existing_open))).size(13))
                .width(Length::Fill)
                .style(button::text)
                .on_press(SidebarMessage::ToggleExisting)
        ]
        .spacing(2);

        if !self.existing_open {
            return col.into();
        }

        for (i, plot) in plots.iter().enumerate() {
            let open = self.existing_plots.contains(&i);
            col = col.push(indent(
                button(text(format!("{} Plot {}  ({})", arrow(open), i + 1, plot.len())).size(12))
                    .width(Length::Fill)
                    .style(button::text)
                    .on_press(SidebarMessage::ToggleExistingPlot(i))
                    .into(),
            ));
            if !open {
                continue;
            }

            let mut members = column![].spacing(3);
            let extras = matches
                .iter()
                .map(|(_, n)| *n)
                .filter(|n| searching && !plot.contains(n))
                .take(MAX_EXTRA_ROWS);

            for (name, checked) in plot
                .iter()
                .map(|n| (n, true))
                .chain(extras.map(|n| (n, false)))
            {
                let signal = name.clone();
                members = members.push(
                    checkbox(checked)
                        .label(name.clone())
                        .size(14)
                        .text_size(12)
                        .on_toggle(move |on| SidebarMessage::SetInPlot {
                            signal: signal.clone(),
                            plot: i,
                            on,
                        }),
                );
            }
            col = col.push(indent(indent(members.into())));
        }

        // Regrens, one entry per signal, in the order they were added.
        let mut regren_names: Vec<&String> = Vec::new();
        for r in regrens {
            if !regren_names.contains(&&r.0) {
                regren_names.push(&r.0);
            }
        }
        col = col.push(indent(
            button(
                text(format!(
                    "{} Regrens  ({})",
                    arrow(self.existing_regrens),
                    regren_names.len()
                ))
                .size(12),
            )
            .width(Length::Fill)
            .style(button::text)
            .on_press(SidebarMessage::ToggleExistingRegrens)
            .into(),
        ));

        if self.existing_regrens {
            let mut members = column![].spacing(3);
            for name in &regren_names {
                let signal = (*name).clone();
                members = members.push(
                    checkbox(true)
                        .label((*name).clone())
                        .size(14)
                        .text_size(12)
                        .on_toggle(move |on| SidebarMessage::SetRegren {
                            signal: signal.clone(),
                            on,
                        }),
                );
                members = members.push(indent(regren_fields(name, regrens, &self.regren_text)));
            }
            let extras = matches
                .iter()
                .map(|(_, n)| *n)
                .filter(|n| searching && !regren_names.contains(n))
                .take(MAX_EXTRA_ROWS);
            for name in extras {
                let signal = name.clone();
                members = members.push(
                    checkbox(false)
                        .label(name.clone())
                        .size(14)
                        .text_size(12)
                        .on_toggle(move |on| SidebarMessage::SetRegren {
                            signal: signal.clone(),
                            on,
                        }),
                );
            }
            col = col.push(indent(indent(members.into())));
        }

        col.into()
    }
}

/// Indents an element by one step.
fn indent(e: Element<'static, SidebarMessage>) -> Element<'static, SidebarMessage> {
    container(e)
        .padding(iced::Padding {
            left: 12.0,
            ..iced::Padding::ZERO
        })
        .into()
}

/// Small compare-value controls for one regren: a polarity checkbox (checked is `>`,
/// unchecked is `<`) and a narrow text box for the threshold.
fn regren_fields(
    name: &str,
    regrens: &[Regren],
    texts: &HashMap<String, String>,
) -> Element<'static, SidebarMessage> {
    let (greater, threshold) = regrens
        .iter()
        .find(|r| r.0 == name)
        .map(|r| (r.1, r.2))
        .unwrap_or((true, 0.0));
    let value = texts
        .get(name)
        .cloned()
        .unwrap_or_else(|| threshold.to_string());

    let (n1, n2) = (name.to_string(), name.to_string());
    row![
        checkbox(greater)
            .label(if greater { ">" } else { "<" })
            .size(12)
            .text_size(11)
            .on_toggle(move |g| SidebarMessage::RegrenGreater {
                signal: n1.clone(),
                greater: g,
            }),
        text_input("0", &value)
            .size(11)
            .padding(2)
            .width(60)
            .on_input(move |t| SidebarMessage::RegrenThreshold {
                signal: n2.clone(),
                text: t,
            }),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}
