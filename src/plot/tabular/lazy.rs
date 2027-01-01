//! `lazy_column` / `lazy_row`: scrollable lists of equally sized items that only
//! build the items on screen (plus the next one).

use iced::advanced::Renderer as _;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer};
use iced::{
    Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, keyboard, mouse,
};
use std::ops::Range;

const BAR: f32 = 10.0;
const MIN_THUMB: f32 = 24.0;

pub struct LazyList<'a, Message> {
    vertical: bool,
    len: usize,
    item: f32, // height of a column item, width of a row item
    view: Box<dyn Fn(usize) -> Element<'a, Message> + 'a>,
    offset: Option<f64>,
    on_scroll: Option<Box<dyn Fn(f64) -> Message + 'a>>,
    scrollbar: bool,
    children: Vec<Element<'a, Message>>, // only the visible ones, built in layout
}

#[derive(Default)]
struct State {
    offset: f64, // f64, so millions of rows stay pixel-accurate
    first: usize,
    grab: Option<f32>,
    modifiers: keyboard::Modifiers,
}

pub fn lazy_column<'a, Message>(
    len: usize,
    item_height: f32,
    view: impl Fn(usize) -> Element<'a, Message> + 'a,
) -> LazyList<'a, Message> {
    LazyList {
        vertical: true,
        len,
        item: item_height,
        view: Box::new(view),
        offset: None,
        on_scroll: None,
        scrollbar: true,
        children: Vec::new(),
    }
}

pub fn lazy_row<'a, Message>(
    len: usize,
    item_width: f32,
    view: impl Fn(usize) -> Element<'a, Message> + 'a,
) -> LazyList<'a, Message> {
    LazyList {
        vertical: false,
        ..lazy_column(len, item_width, view)
    }
}

impl<'a, Message> LazyList<'a, Message> {
    /// Let the app own the scroll position, e.g. to keep several rows in step.
    pub fn synced(mut self, offset: f64, on_scroll: impl Fn(f64) -> Message + 'a) -> Self {
        self.offset = Some(offset);
        self.on_scroll = Some(Box::new(on_scroll));
        self
    }

    pub fn scrollbar(mut self, show: bool) -> Self {
        self.scrollbar = show;
        self
    }

    fn length(&self, size: Size) -> f32 {
        if self.vertical {
            size.height
        } else {
            size.width
        }
    }

    fn max_offset(&self, length: f32) -> f64 {
        (self.len as f64 * self.item as f64 - length as f64).max(0.0)
    }

    fn current(&self, state: &State, length: f32) -> f64 {
        self.offset
            .unwrap_or(state.offset)
            .clamp(0.0, self.max_offset(length))
    }

    fn range(&self, offset: f64, length: f32) -> Range<usize> {
        let item = self.item as f64;
        let first = (offset / item) as usize;
        let last = ((offset + length as f64) / item).ceil() as usize + 1; // + the next one
        first.min(self.len)..last.min(self.len)
    }

    /// Scrollbar track and thumb, if there is anything to scroll.
    fn bar(&self, b: Rectangle, offset: f64) -> Option<(Rectangle, Rectangle)> {
        let length = self.length(b.size());
        let max = self.max_offset(length);
        if !self.scrollbar || max == 0.0 {
            return None;
        }
        let thumb = (length * (length as f64 / (max + length as f64)) as f32)
            .max(MIN_THUMB)
            .min(length);
        let at = (length - thumb) * (offset / max) as f32;
        Some(if self.vertical {
            let x = b.x + b.width - BAR;
            (
                Rectangle { x, width: BAR, ..b },
                Rectangle {
                    x,
                    y: b.y + at,
                    width: BAR,
                    height: thumb,
                },
            )
        } else {
            let y = b.y + b.height - BAR;
            (
                Rectangle {
                    y,
                    height: BAR,
                    ..b
                },
                Rectangle {
                    x: b.x + at,
                    y,
                    width: thumb,
                    height: BAR,
                },
            )
        })
    }

    fn scroll_to(
        &mut self,
        state: &mut State,
        to: f64,
        length: f32,
        shell: &mut Shell<'_, Message>,
    ) {
        let to = to.clamp(0.0, self.max_offset(length));
        if to == self.current(state, length) {
            return;
        }
        match &self.on_scroll {
            Some(f) => {
                self.offset = Some(to);
                shell.publish(f(to));
            }
            None => state.offset = to,
        }
        shell.invalidate_layout(); // rebuild the visible children
        shell.request_redraw();
        shell.capture_event();
    }
}

impl<Message> Widget<Message, Theme, Renderer> for LazyList<'_, Message> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    // Children are diffed in `layout`, once we know which ones exist
    fn diff(&self, _tree: &mut Tree) {}

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.max();
        let length = self.length(size);
        let state = tree.state.downcast_mut::<State>();
        let offset = self.current(state, length);
        if self.offset.is_none() {
            state.offset = offset;
        }
        let range = self.range(offset, length);

        // Keep each item's widget state with it as the window slides
        let n = tree.children.len();
        if n > 0 {
            if range.start >= state.first {
                tree.children.rotate_left((range.start - state.first) % n);
            } else {
                tree.children.rotate_right((state.first - range.start) % n);
            }
        }
        state.first = range.start;

        self.children = range.clone().map(&self.view).collect();
        tree.diff_children(&self.children);

        let bar = if self.scrollbar && self.max_offset(length) > 0.0 {
            BAR
        } else {
            0.0
        };
        let item_size = if self.vertical {
            Size::new((size.width - bar).max(0.0), self.item)
        } else {
            Size::new(self.item, (size.height - bar).max(0.0))
        };
        let item_limits = layout::Limits::new(Size::ZERO, item_size);
        let item = self.item;
        let vertical = self.vertical;

        let nodes = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(range)
            .map(|((child, tree), i)| {
                let at = (i as f64 * item as f64 - offset) as f32;
                let position = if vertical {
                    Point::new(0.0, at)
                } else {
                    Point::new(at, 0.0)
                };
                child
                    .as_widget_mut()
                    .layout(tree, renderer, &item_limits)
                    .move_to(position)
            })
            .collect();

        layout::Node::with_children(size, nodes)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let length = self.length(bounds.size());
        let state = tree.state.downcast_mut::<State>();
        let offset = self.current(state, length);
        let bar = self.bar(bounds, offset);
        let over_bar = bar.is_some_and(|(track, _)| cursor.is_over(track));

        // Scrollbar first, so items underneath don't get the click
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(m)) => state.modifiers = *m,
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => state.grab = None,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if over_bar => {
                if let (Some((_, thumb)), Some(p)) = (bar, cursor.position()) {
                    let (from, len) = if self.vertical {
                        (p.y - thumb.y, thumb.height)
                    } else {
                        (p.x - thumb.x, thumb.width)
                    };
                    // A click on the bare track centres the thumb there
                    state.grab = Some(if (0.0..len).contains(&from) {
                        from
                    } else {
                        len / 2.0
                    });
                    shell.capture_event();
                }
            }
            _ => {}
        }
        if let (Some(grab), Some((track, thumb)), Some(p)) = (state.grab, bar, cursor.position()) {
            let (pos, free) = if self.vertical {
                (p.y - track.y - grab, track.height - thumb.height)
            } else {
                (p.x - track.x - grab, track.width - thumb.width)
            };
            let to = (pos / free.max(1.0)).clamp(0.0, 1.0) as f64 * self.max_offset(length);
            self.scroll_to(state, to, length, shell);
            return;
        }
        if shell.is_event_captured() {
            return;
        }

        let child_cursor = if cursor.is_over(bounds) && !over_bar {
            cursor
        } else {
            mouse::Cursor::Unavailable
        };
        let visible = bounds.intersection(viewport).unwrap_or_default();
        for ((child, tree), layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                tree,
                event,
                layout,
                child_cursor,
                renderer,
                clipboard,
                shell,
                &visible,
            );
        }

        // Wheel last: a nested list gets the chance to take it first
        if let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event {
            if shell.is_event_captured() || !cursor.is_over(bounds) {
                return;
            }
            let state = tree.state.downcast_mut::<State>();
            let (mut x, mut y) = match *delta {
                mouse::ScrollDelta::Lines { x, y } => (x * 60.0, y * 60.0),
                mouse::ScrollDelta::Pixels { x, y } => (x, y),
            };
            if state.modifiers.shift() && x == 0.0 {
                (x, y) = (y, 0.0);
            }
            let (along, across) = if self.vertical { (y, x) } else { (x, y) };
            if along.abs() > across.abs() {
                let to = self.current(state, length) - along as f64;
                self.scroll_to(state, to, length, shell);
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(visible) = bounds.intersection(viewport) else {
            return;
        };
        renderer.with_layer(visible, |renderer| {
            for ((child, tree), layout) in self
                .children
                .iter()
                .zip(&tree.children)
                .zip(layout.children())
            {
                child
                    .as_widget()
                    .draw(tree, renderer, theme, style, layout, cursor, &visible);
            }
        });

        let state = tree.state.downcast_ref::<State>();
        let offset = self.current(state, self.length(bounds.size()));
        if let Some((track, thumb)) = self.bar(bounds, offset) {
            let text = theme.palette().text;
            renderer.with_layer(visible, |renderer| {
                for (area, a) in [(track, 0.1), (thumb, 0.45)] {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: area,
                            ..Default::default()
                        },
                        Color { a, ..text },
                    );
                }
            });
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if !cursor.is_over(layout.bounds()) {
            return mouse::Interaction::None;
        }
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, tree), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }
}

impl<'a, Message: 'a> From<LazyList<'a, Message>> for Element<'a, Message> {
    fn from(list: LazyList<'a, Message>) -> Self {
        Element::new(list)
    }
}
