//! Volt's own page of Settings: the readings along the bottom, applying your
//! settings at sign-in, and keeping downloaded drivers. What starts at sign-in and the tray are on the Tray
//! page ([`set_start`] is here, beside the other sign-in change). [`Profile`]
//! is the view; [`change`] edits it and writes it in the background.

use std::sync::atomic::Ordering;

use gpui::{prelude::*, *};

use crate::family::kit::toggle;
use crate::family::panel;
use crate::hw::autostart::SignIn;
use crate::profile::{Profile, SAVES_IN_FLIGHT};
use crate::tasks::{self, Task};
use crate::theme::{self, fs};

/// Changes the profile and writes it out in the background. Starts from what
/// is on disk, so a change the tray made a moment ago isn't written over.
pub fn change(profile: &mut Profile, edit: impl FnOnce(&mut Profile), cx: &mut Context<Profile>) {
    if SAVES_IN_FLIGHT.load(Ordering::SeqCst) == 0
        && let Some(disk) = Profile::from_disk()
    {
        *profile = profile.merged_from_disk(disk);
    }
    let before = profile.clone();
    edit(profile);
    if *profile == before {
        return;
    }
    profile.save_in_background();
    cx.notify();
}

/// Creates or removes the sign-in task (one UAC prompt), then records the choice.
fn set_sign_in(on: bool, cx: &mut Context<Profile>) {
    let task = Task::SignIn { on, user: tasks::current_user() };
    let (tx, rx) = flume::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send(tasks::run(&task).map_err(|e| e.to_string()));
    });
    cx.spawn(async move |this, cx| {
        if let Ok(result) = rx.recv_async().await {
            this.update(cx, |p, cx| match result {
                Ok(()) => change(p, |p| p.apply_at_sign_in = on, cx),
                // Said No to Windows' question: nothing went wrong.
                Err(e) if e == "Cancelled" => {}
                Err(e) => {
                    p.last_error = Some(e);
                    cx.notify();
                }
            })
            .ok();
        }
    })
    .detach();
}

/// Sets what starts at sign-in (the Run key), then records the choice. No
/// UAC: the Run key is the user's own.
pub fn set_start(what: SignIn, cx: &mut Context<Profile>) {
    let (tx, rx) = flume::bounded(1);
    std::thread::spawn(move || {
        let result = crate::hw::autostart::set_at_sign_in(what);
        let _ = tx.send(result.map_err(|e| format!("{e:#}")));
    });
    cx.spawn(async move |this, cx| {
        if let Ok(result) = rx.recv_async().await {
            this.update(cx, |p, cx| match result {
                Ok(()) => change(
                    p,
                    |p| {
                        p.sign_in = what;
                        p.last_error = None;
                    },
                    cx,
                ),
                Err(e) => {
                    p.last_error = Some(e);
                    cx.notify();
                }
            })
            .ok();
        }
    })
    .detach();
}

impl Render for Profile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let apply = self.apply_at_sign_in;
        let delete = self.delete_downloads;
        let readings = !self.hide_readings;
        let small = || div().text_size(fs(12.)).line_height(px(18.));
        div()
            .flex()
            .flex_col()
            .child(panel::row(
                "Readings along the bottom",
                Some("Temperatures, fans, power profile and battery".into()),
                true,
                toggle("pref-readings", readings, false)
                    .on_click(cx.listener(move |p, _, _, cx| change(p, |p| p.hide_readings = readings, cx))),
            ))
            .child(panel::row(
                "Apply my settings when I sign in",
                Some("Profile, fan curves, limits and GPU tuning".into()),
                false,
                toggle("pref-sign-in", apply, false).on_click(cx.listener(move |p, _, _, cx| {
                    p.last_error = None;
                    set_sign_in(!apply, cx);
                })),
            ))
            .when_some(self.last_error.clone(), |d, e| d.child(small().pb(px(10.)).text_color(theme::danger()).child(e)))
            .child(panel::row(
                "Delete driver downloads after installing",
                None,
                false,
                toggle("pref-delete", delete, false)
                    .on_click(cx.listener(move |p, _, _, cx| change(p, |p| p.delete_downloads = !delete, cx))),
            ))
            .child(small().pt(px(10.)).border_t_1().border_color(theme::border()).text_color(theme::text_faint()).child(
                "The firmware forgets curves and limits when the laptop restarts. A scheduled task has Volt set \
                 them again and quit, so nothing stays running. Turning it on or off asks for administrator rights.",
            ))
    }
}
