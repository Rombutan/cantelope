use iced::Alignment::Center;
use iced::{
    Element, Length, Size, Subscription, alignment, keyboard, time, widget::Button, widget::Column,
    widget::Row, widget::Text, widget::responsive, widget::scrollable, widget::text_input,
    window::icon::from_file_data,
};

use iced::widget::container;
use plotters_iced2::ChartWidget;
use std::collections::HashMap;
use std::time::Instant;
use std::{f64, usize};

use crate::store::{self, MessageSend};

use crate::args::{Args, SelectedTheme};
use crate::dispatcher::DataInterfaceType;

mod chart;
mod send;
mod sidebar;
mod status;
mod tables;
mod tabular;
mod theme;
use chart::SignalChart;
use send::MessageSendTable;
use sidebar::{SidebarMessage, SignalSidebar};
use status::SignalStatus;
use tables::NodeTable;
use tabular::TabularView;
use theme::{mode_to_theme, state_to_theme};

pub const WINDOW_TITLE: &str = concat!("Cantelope  -  ", env!("GIT_HASH"));

const MIN_PLOT_HEIGHT: f32 = 150.0; // smallest a plot is allowed to get
const PLOT_SPACING: f32 = 5.0;

#[derive(Debug, Clone)]
pub enum Tab {
    Plot,
    Signals,
    Send,
    Tabular,
}

pub struct PlotWindow {
    store: store::TableStore,
    last_redraw: Instant,
    args: Args,
    play: bool,
    time_range_text: String,
    x_window: f64,
    x_end: f64,
    x_live_attach: bool,
    theme_mode: iced::theme::Mode,
    theme: iced::Theme,
    current_tab: Tab,
    sidebar: SignalSidebar,
    current_send_msg: String,
    send_inputs: HashMap<(String, String), String>,
    tabular: TabularView,
}

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    Pause,
    TimeRange(String),
    Live(bool),
    AdjustEndTime(f64),
    BumpTime(bool),
    PlotChanged((usize, String)),
    ThemeChanged(iced::theme::Mode),
    SetTab(Tab),
    TableScrolledX(f64),
    Sidebar(SidebarMessage),
    SetSend(String),
    SendFrame(MessageSend),
    SignalEdited {
        message: String,
        signal: String,
        value: String,
    },
    SetView {
        start: f64,
        end: f64,
    },
    Nothing,
}

impl PlotWindow {
    pub fn run(store: store::TableStore, _args: Args) -> iced::Result {
        store.wait_until_ready();
        let args = _args.clone();
        iced::application(
            {
                move || {
                    let time_range;
                    if matches!(args.interface, DataInterfaceType::Parquet { .. }) {
                        let cols = store.read_columns();
                        let current_index = cols.first().unwrap().len() - 1;
                        time_range = match cols.first() {
                            Some(store::GenericColumn::F64(c)) if !c.values.is_empty() => {
                                c.values[current_index]
                            }
                            _ => 30000.0,
                        };
                    } else {
                        time_range = 3000.0
                    }
                    (
                        PlotWindow {
                            store: store.clone_ref(),
                            last_redraw: Instant::now(),
                            args: args.clone(),
                            play: true,
                            time_range_text: (time_range as u32).to_string(),
                            x_window: time_range,
                            x_end: 0.0,
                            x_live_attach: true,
                            theme_mode: match args.theme_mode {
                                SelectedTheme::Light => iced::theme::Mode::Light,
                                SelectedTheme::Dark => iced::theme::Mode::Dark,
                                SelectedTheme::System => iced::theme::Mode::Light,
                            },
                            current_tab: Tab::Plot,
                            sidebar: SignalSidebar::new(),
                            current_send_msg: "None".to_string(),
                            send_inputs: HashMap::new(),
                            tabular: TabularView::new(
                                store.clone_ref(),
                                mode_to_theme(&iced::theme::Mode::Light),
                            ),
                            // theme: mode_to_theme(&iced::theme::Mode::Light),
                            theme: mode_to_theme(match args.theme_mode {
                                SelectedTheme::Light => &iced::theme::Mode::Light,
                                SelectedTheme::Dark => &iced::theme::Mode::Dark,
                                SelectedTheme::System => &iced::theme::Mode::Light,
                            }),
                        },
                        // iced::system::theme().map(Message::ThemeChanged),
                        match args.theme_mode {
                            SelectedTheme::System => {
                                iced::system::theme().map(Message::ThemeChanged)
                            }
                            _ => iced::Task::none(),
                        },
                    )
                }
            },
            PlotWindow::update,
            PlotWindow::view,
        )
        .subscription(PlotWindow::subscription)
        .title(WINDOW_TITLE)
        .theme(state_to_theme)
        .window(iced::window::Settings {
            size: Size::new(1400.0, 1000.0),
            icon: from_file_data(include_bytes!("../../assets/icon.png"), None).ok(),
            ..Default::default()
        })
        .centered()
        .run()
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Tick => {
                if self.play {
                    self.last_redraw = Instant::now();
                }
            }
            Message::TimeRange(value) => {
                self.time_range_text = value;
                if let Ok(x_w) = self.time_range_text.parse() {
                    self.x_window = x_w;
                }
            }
            Message::ThemeChanged(mode) => {
                self.theme_mode = mode;
                self.theme = mode_to_theme(&mode);
            }
            Message::BumpTime(up) => {
                if up {
                    self.x_window = self.x_window + 1000.0;
                } else if self.x_window > 1100.0 {
                    // Minimum time is 100 msec I guess
                    self.x_window = self.x_window - 1000.0;
                } else if self.x_window > 200.0 {
                    self.x_window = self.x_window - 100.0;
                }
                self.time_range_text = self.x_window.to_string();
            }
            Message::Live(live) => {
                if self.x_live_attach {
                    if !live {
                        self.x_live_attach = false;
                    }
                } else {
                    if live {
                        self.x_live_attach = true;
                    }
                }
            }
            Message::AdjustEndTime(adjustment) => {
                if !self.x_live_attach {
                    self.x_end += adjustment;
                } else {
                    if adjustment < 0.1 {
                        self.x_live_attach = false;
                        self.x_end = self.store.get_latest_valid_value_by_index(0).unwrap_or(0.0)
                            + adjustment;
                    }
                }
                if self.x_end >= self.store.get_latest_valid_value_by_index(0).unwrap_or(0.0) {
                    self.x_end = self.store.get_latest_valid_value_by_index(0).unwrap_or(0.0);
                }
            }
            Message::SetTab(tab) => {
                self.current_tab = tab;
            }
            Message::Sidebar(msg) => {
                // args is owned by the window, so the sidebar can edit args.plots directly.
                self.sidebar.update(msg, &mut self.args);
            }
            Message::SetSend(frame) => {
                self.current_send_msg = frame;
                self.current_tab = Tab::Send;
            }
            Message::SendFrame(frame) => {
                let mut sends = self.store.sends.write();
                sends.push(frame);
            }
            Message::SignalEdited {
                message,
                signal,
                value,
            } => {
                self.send_inputs.insert((message, signal), value);
            }
            Message::SetView { start, end } => {
                let latest = self.store.get_latest_valid_value_by_index(0).unwrap_or(0.0);
                self.x_window = (end - start).max(10.0); // 10 ms minimum
                self.time_range_text = format!("{:.0}", self.x_window);
                if end >= latest - 1e-3 {
                    self.x_end = latest;
                } else {
                    self.x_end = end;
                    self.x_live_attach = false;
                }
            }
            Message::TableScrolledX(x) => self.tabular.scrolled_x(x),
            Message::Nothing => {}
            _ => {}
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let timer = time::every(std::time::Duration::from_millis(1000 / 30)).map(|_| Message::Tick);

        let keyboard = keyboard::listen().map(|event| match event {
            keyboard::Event::KeyPressed { key, modifiers, .. } => {
                use keyboard::key::Named;

                // Horizontal panning only: ctrl = 10x, ctrl+shift = 100x
                let h_mult = if modifiers.control() && modifiers.shift() {
                    100.0
                } else if modifiers.control() {
                    10.0
                } else {
                    1.0
                };

                match key {
                    keyboard::Key::Named(Named::Space) | keyboard::Key::Named(Named::Pause) => {
                        Message::Pause
                    }
                    keyboard::Key::Named(Named::ArrowUp) => Message::BumpTime(true),
                    keyboard::Key::Named(Named::ArrowDown) => Message::BumpTime(false),
                    keyboard::Key::Named(Named::ArrowLeft) => {
                        Message::AdjustEndTime(-100.0 * h_mult)
                    }
                    keyboard::Key::Named(Named::ArrowRight) => {
                        Message::AdjustEndTime(100.0 * h_mult)
                    }
                    keyboard::Key::Named(Named::Enter) => Message::Live(true),
                    _ => Message::Nothing,
                }
            }
            _ => Message::Nothing,
        });

        Subscription::batch(vec![timer, keyboard])
    }

    fn view(&self) -> Element<'_, Message> {
        use iced::widget::row;

        let mut controls = Row::new()
            .spacing(10)
            .padding(10)
            .push(self.sidebar.toggle_button().map(Message::Sidebar))
            .push(Button::new("Plots").on_press(Message::SetTab(Tab::Plot)))
            .push(Button::new("Tabular").on_press(Message::SetTab(Tab::Tabular)));

        if !matches!(self.args.interface, DataInterfaceType::Parquet { .. }) {
            controls =
                controls.push(Button::new("Signals").on_press(Message::SetTab(Tab::Signals)));
        }

        controls = controls
            .push(Text::new(format!("Period(ms):")).align_y(Center))
            .push(
                text_input("3000", &self.time_range_text)
                    .on_input(Message::TimeRange)
                    .width(100),
            )
            .push(Text::new(format!("File: {}", self.args.interface)).align_y(Center));

        let status_row =
            self.args
                .regrens
                .iter()
                .fold(row![].spacing(10).padding(10), |row, tuple| {
                    // .clone() the tuple (or the strings inside it)
                    // so SignalStatus owns the data, not a reference to the lock
                    row.push(SignalStatus::new(tuple.clone(), self.store.clone_ref()).view())
                });

        let plots = responsive(move |size| {
            let n = self.args.plots.len().max(1) as f32;

            // Height each plot would get if they all shared the space evenly
            let fit_height = (size.height - PLOT_SPACING * (n - 1.0)) / n;
            let plot_height = fit_height.floor().max(MIN_PLOT_HEIGHT);

            let charts = self.args.plots.iter().map(|plot_group| {
                Element::from(
                    ChartWidget::new(SignalChart {
                        store: self.store.clone_ref(),
                        time_range: &self.x_window,
                        end_time: &self.x_end,
                        live_attach: &self.x_live_attach,
                        toplot: plot_group.clone(),
                        theme: self.theme.clone(),
                    })
                    .width(Length::Fill)
                    .height(Length::Fixed(plot_height)),
                )
            });

            scrollable(Column::with_children(charts).spacing(PLOT_SPACING)).into()
        });

        let tables = {
            let nodes = self.store.nodes.read();
            let mut node_names: Vec<_> = nodes.keys().collect();
            node_names.sort();

            let cells = node_names.into_iter().map(|name| -> Element<'_, Message> {
                container(
                    NodeTable::new(name.to_string(), self.store.clone_ref(), self.theme.clone())
                        .view(),
                )
                .width(Length::Shrink)
                .clip(true)
                .into()
            });

            scrollable(
                Row::with_children(cells)
                    .spacing(15)
                    .align_y(alignment::Vertical::Top)
                    .wrap()
                    .vertical_spacing(15),
            )
            .width(Length::Fill)
            .height(Length::Fill)
        };

        let content = Column::new()
            .spacing(5)
            .width(Length::Fill)
            .height(Length::Fill)
            .push(controls)
            .push(status_row);

        let content = match self.current_tab {
            Tab::Plot => {
                let mut signal_names: Vec<String> = self
                    .store
                    .signalmap
                    .read()
                    .keys()
                    .filter(|k| k.as_str() != "Time_ms")
                    .cloned()
                    .collect();
                signal_names.sort();

                content.push(
                    row![
                        self.sidebar
                            .view(&signal_names, &self.args.plots, &self.args.regrens)
                            .map(Message::Sidebar),
                        plots
                    ]
                    .width(Length::Fill)
                    .height(Length::Fill),
                )
            }
            Tab::Signals => content.push(tables),
            Tab::Send => content.push(
                MessageSendTable::new(
                    self.store
                        .nodes
                        .read()
                        .values()
                        .flatten()
                        .cloned()
                        .find(|m| m.name() == self.current_send_msg.as_str())
                        .unwrap(),
                    self.store.clone_ref(),
                    self.theme.clone(),
                    self.send_inputs
                        .iter()
                        .filter(|((m, _), _)| *m == self.current_send_msg)
                        .map(|((_, s), v)| (s.clone(), v.clone()))
                        .collect(),
                )
                .view(),
            ),
            Tab::Tabular => content.push(self.tabular.view()).width(Length::Fill),
        };

        content.into()
    }
}

// impl Default for PlotWindow {
//     fn default() -> Self {
//         Self {
//             receiver: None,
//             signals: HashMap::new(),
//             last_redraw: Instant::now(),
//         }
//     }
// }
