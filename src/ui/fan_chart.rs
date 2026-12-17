//! The fan curve chart: eight points, one per temperature step, spaced
//! evenly across; drag a point up or down to change its fan duty. Painted
//! straight into a canvas (grid, curve, points), with the labels as text.

use gpui::{prelude::*, *};

use crate::family::kit::mono;
use crate::hw::asus::Curve;
use crate::theme;
use crate::viewer::Console;

const HEIGHT: f32 = 210.;
/// Room above and below the plot for the points.
pub const PAD: f32 = 10.;
/// The duty scale at the left.
const SCALE_W: f32 = 36.;

/// Where point `i` of 8 sits across a plot `width` wide.
fn point_x(i: usize, width: f32) -> f32 {
    (i as f32 + 0.5) * width / 8.
}

impl Console {
    pub(crate) fn render_fan_chart(&self, curve: Curve, cx: &mut Context<Self>) -> Div {
        let measured = self.curve_bounds.clone();
        let dragging = self.curve_drag;
        let (accent, grid, inside) = (theme::accent(), theme::border(), theme::elevated());

        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height) - 2. * PAD;
            let origin = bounds.origin;
            let at = |i: usize, duty: u8| {
                point(origin.x + px(point_x(i, w)), origin.y + px(PAD + h * (1. - duty as f32 / 100.)))
            };
            for q in 0..=4 {
                let y = origin.y + px(PAD + h * q as f32 / 4.);
                window.paint_quad(fill(Bounds::new(point(origin.x, y), size(px(w), px(1.))), grid));
            }
            // The area under the curve.
            let mut under = PathBuilder::fill();
            under.move_to(at(0, 0));
            (0..8).for_each(|i| under.line_to(at(i, curve.duty[i])));
            under.line_to(at(7, 0));
            under.close();
            if let Ok(path) = under.build() {
                window.paint_path(path, accent.opacity(0.12));
            }
            let mut line = PathBuilder::stroke(px(2.));
            line.move_to(at(0, curve.duty[0]));
            (1..8).for_each(|i| line.line_to(at(i, curve.duty[i])));
            if let Ok(path) = line.build() {
                window.paint_path(path, accent);
            }
            for (i, duty) in curve.duty.into_iter().enumerate() {
                let (center, held) = (at(i, duty), dragging == Some(i));
                let d = if held { 14. } else { 11. };
                let knob = Bounds::new(point(center.x - px(d / 2.), center.y - px(d / 2.)), size(px(d), px(d)));
                window.paint_quad(
                    fill(knob, if held { accent } else { inside })
                        .corner_radii(px(d / 2.))
                        .border_widths(px(2.))
                        .border_color(accent),
                );
            }
        };

        let scale = mono(11.)
            .flex_none()
            .w(px(SCALE_W))
            .h(px(HEIGHT))
            .py(px(PAD - 8.))
            .line_height(px(16.))
            .flex()
            .flex_col()
            .justify_between()
            .items_end()
            .text_color(theme::text_faint())
            .children(["100%", "75%", "50%", "25%", "0%"]);
        let plot = div()
            .id("fan-chart")
            .flex_1()
            .h(px(HEIGHT))
            .relative()
            .cursor(CursorStyle::ResizeUpDown)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, _, cx| this.curve_pointer_down(e.position, cx)),
            )
            .child(canvas(move |bounds, _, _| measured.set(bounds), paint).absolute().inset_0());
        // The temperature under each point, and its duty.
        let labels = (0..8).map(|i| {
            let held = dragging == Some(i);
            mono(11.)
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .line_height(px(16.))
                .child(div().text_color(theme::text_muted()).child(format!("{}°C", curve.temps[i])))
                .child(
                    div()
                        .text_color(if held { theme::accent() } else { theme::text_faint() })
                        .child(format!("{}%", curve.duty[i])),
                )
        });

        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().flex().gap(px(10.)).child(scale).child(plot))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(div().flex_none().w(px(SCALE_W)))
                    .child(div().flex_1().flex().children(labels)),
            )
    }
}
