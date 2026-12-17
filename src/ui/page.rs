//! What the pages are built from besides the shared widgets
//! ([`crate::family::kit`]): the page's column and headline, sections, cards
//! of rows, steppers, readings and notices (docs/DESIGN.md, Pages).

use gpui::{prelude::*, *};

use crate::family::kit::{Kind, heading, icon, icon_button, mono, segment, segments};
use crate::theme::{self, fs, r};

/// The page's column is at most this wide.
const MAX_W: f32 = 820.;

/// `room`: what the readings cover at the bottom.
pub fn frame(body: impl IntoElement, room: f32) -> impl IntoElement {
    div()
        .w_full()
        .px(px(28.))
        .pt(px(20.))
        // The last row clears the readings floating over the page.
        .pb(px(24. + room))
        .flex()
        .flex_col()
        .items_center()
        .child(div().w_full().max_w(px(MAX_W)).child(body))
}

/// A page's sections, one under another.
pub fn stack() -> Div {
    div().flex().flex_col().gap(px(22.))
}

/// The page's name and a line about it.
pub fn header(title: impl Into<SharedString>, about: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .px(px(2.))
        .child(div().text_size(fs(17.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .child(div().line_height(px(19.)).text_color(theme::text_muted()).child(about.into()))
}

/// A titled group.
pub fn section(title: impl Into<SharedString>) -> Div {
    section_with(title, div())
}

/// A section with something at the right of its title (a choice, a button).
pub fn section_with(title: impl Into<SharedString>, right: impl IntoElement) -> Div {
    div().flex().flex_col().gap(px(8.)).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(2.))
            .min_h(px(20.))
            .child(heading(title))
            .child(right),
    )
}

/// The panel things sit on.
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(r(14.))
        .bg(theme::elevated())
        .border_1()
        .border_color(theme::border())
}

/// A card of rows, with a line between them.
pub fn rows(rows: impl IntoIterator<Item = Div>) -> Div {
    card().children(
        rows.into_iter()
            .enumerate()
            .map(|(i, row)| row.when(i > 0, |d| d.border_t_1().border_color(theme::border()))),
    )
}

/// A setting: its name and a few words about it, and its control, which moves
/// under them where there isn't room beside.
pub fn row(name: impl IntoElement, about: impl Into<SharedString>, control: impl IntoElement) -> Div {
    let about = about.into();
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x(px(20.))
        .gap_y(px(8.))
        .min_h(px(54.))
        .px(px(16.))
        .py(px(10.))
        .child(
            div()
                .flex_1()
                .min_w(px(220.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(div().font_weight(FontWeight::MEDIUM).child(name))
                .when(!about.is_empty(), |d| {
                    d.child(div().text_size(fs(12.)).line_height(px(17.)).text_color(theme::text_faint()).child(about))
                }),
        )
        .child(div().flex_none().child(control))
}

/// One of a few in [`segments`], which can't always be picked.
pub fn choice(id: impl Into<ElementId>, text: impl Into<SharedString>, on: bool, enabled: bool) -> Stateful<Div> {
    segment(id, text, on).when(!enabled, |d| d.opacity(0.4).cursor_default())
}

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A value between a minus and a plus. `changed`: not applied yet.
pub fn stepper(
    id: &str,
    value: impl Into<SharedString>,
    changed: bool,
    minus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    plus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let button = |name: &str, press: Click| {
        icon_button(SharedString::from(format!("{id}-{name}")), name, false, true)
            .h_full()
            .rounded(r(7.))
            .on_click(press)
    };
    segments()
        .items_center()
        .child(button("minus", Box::new(minus)))
        .child(
            mono(12.)
                .min_w(px(82.))
                .flex()
                .justify_center()
                .text_color(if changed { theme::accent() } else { theme::text() })
                .child(value.into()),
        )
        .child(button("plus", Box::new(plus)))
}

/// A reading: its name, a large number with its unit, and what it's out of.
pub fn stat(name: &'static str, value: impl Into<SharedString>, unit: &'static str, detail: Option<String>) -> Div {
    card()
        .flex_1()
        .min_w(px(180.))
        .px(px(14.))
        .py(px(12.))
        .child(div().text_size(fs(12.)).text_color(theme::text_muted()).child(name))
        .child(
            div()
                .mt(px(4.))
                .flex()
                .items_baseline()
                .gap(px(5.))
                .child(mono(21.).line_height(px(28.)).child(value.into()))
                .child(mono(12.).text_color(theme::text_muted()).child(unit)),
        )
        .child(mono(11.).h(px(16.)).text_color(theme::text_faint()).child(detail.unwrap_or_default()))
}

/// Why something is missing, or what is going on: an icon and a sentence.
pub fn notice(name: &'static str, text: impl Into<SharedString>) -> Div {
    card()
        .flex_row()
        .items_start()
        .gap(px(10.))
        .px(px(14.))
        .py(px(11.))
        .child(div().mt(px(2.)).child(icon(name, 16., theme::text_muted())))
        .child(div().flex_1().min_w_0().line_height(px(19.)).text_color(theme::text_muted()).child(text.into()))
}

/// A few words of small print under a section.
pub fn note(text: impl Into<SharedString>) -> Div {
    div().px(px(2.)).text_size(fs(12.)).line_height(px(18.)).text_color(theme::text_faint()).child(text.into())
}

/// Buttons side by side, under what they act on.
pub fn buttons() -> Div {
    div().pt(px(2.)).flex().flex_wrap().items_center().gap(px(8.))
}

/// The kind of a button that saves something: it fills with the accent only
/// while there is something to save.
pub fn primary_when(ready: bool) -> Kind {
    if ready { Kind::Primary } else { Kind::Plain }
}

/// The shield on a button that asks Windows for administrator rights.
pub fn admin_mark(kind: Kind) -> Svg {
    icon("shield", 14., if kind == Kind::Primary { theme::on_accent() } else { theme::text_muted() })
}

/// How far something is, with its caption above. `None`: no telling.
pub fn progress(caption: impl Into<SharedString>, fraction: Option<f32>) -> Div {
    let bar = div().h_full().rounded(theme::pill()).bg(theme::accent());
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(div().text_color(theme::text_muted()).child(caption.into()))
        .child(div().h(px(5.)).w_full().rounded(theme::pill()).bg(theme::track()).overflow_hidden().child(match fraction {
            Some(f) => bar.w(relative(f.clamp(0., 1.))).into_any_element(),
            None => bar
                .w(relative(0.28))
                .with_animation(
                    "progress-indeterminate",
                    Animation::new(std::time::Duration::from_millis(1100)).repeat().with_easing(ease_in_out),
                    |el, t| el.ml(relative(-0.28 + 1.28 * t)),
                )
                .into_any_element(),
        }))
}

/// "1.04 GB", "412 MB"
pub fn bytes(n: u64) -> String {
    const MB: f64 = 1024. * 1024.;
    let mb = n as f64 / MB;
    if mb >= 1000. { format!("{:.2} GB", mb / 1024.) } else { format!("{mb:.0} MB") }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes() {
        assert_eq!(super::bytes(1_035_605_192), "988 MB");
        assert_eq!(super::bytes(2 << 30), "2.00 GB");
        assert_eq!(super::bytes(412 * 1024 * 1024), "412 MB");
    }
}
