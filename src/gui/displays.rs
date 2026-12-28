//! The displays in the header of the window

use super::status::Status;
use crate::{Display, HdrStatus, MainWindow};
use easyhdr::controller::AppState;
use easyhdr::hdr::{DisplayState, Resolution};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

/// How many displays the header has room for
const MAX_SHOWN: usize = 3;

/// Of a display that does not tell its resolution
const STANDARD_ASPECT: f32 = 16.0 / 9.0;

pub(super) fn show(window: &MainWindow, state: &AppState, status: &Status) {
    let header = window.global::<HdrStatus>();
    let (displays, more) = select(state);
    update(&header, displays);
    header.set_more(i32::try_from(more).unwrap_or(i32::MAX));
    header.set_available(state.hdr_available);
    header.set_reason(status.reason.as_str().into());
    header.set_summary(status.summary(&state.displays, state.hdr_enabled).into());
}

/// Whether `display` is in HDR. One that does not tell is taken to be like the others.
pub(super) fn is_on(display: &DisplayState, hdr_enabled: bool) -> bool {
    display.supports_hdr && display.hdr_on.unwrap_or(hdr_enabled)
}

/// The displays to show, those with HDR first, and the number of the others
fn select(state: &AppState) -> (Vec<Display>, usize) {
    let mut displays: Vec<_> = state.displays.iter().collect();
    displays.sort_by_key(|display| !display.supports_hdr);
    let shown: Vec<_> = displays
        .iter()
        .take(MAX_SHOWN)
        .map(|display| Display {
            name: display.name.as_str().into(),
            aspect: aspect(display),
            hdr: display.supports_hdr,
            on: is_on(display, state.hdr_enabled),
        })
        .collect();
    let more = displays.len() - shown.len();
    (shown, more)
}

/// Width divided by height, within what the drawing of a monitor can take
#[expect(
    clippy::cast_precision_loss,
    reason = "Resolutions are far below the limit of 2^24"
)]
fn aspect(display: &DisplayState) -> f32 {
    let aspect = display
        .resolution
        .map_or(STANDARD_ASPECT, |Resolution { width, height }| {
            width as f32 / height as f32
        });
    // The words do not fit on a narrow screen
    let narrowest = if display.supports_hdr { 1.5 } else { 0.5 };
    aspect.clamp(narrowest, 4.0)
}

/// Change the rows in place: a new monitor would show its state without fading to it
fn update(header: &HdrStatus, displays: Vec<Display>) {
    let model = header.get_displays();
    match model.as_any().downcast_ref::<VecModel<Display>>() {
        Some(rows) if rows.row_count() == displays.len() => {
            for (index, display) in displays.into_iter().enumerate() {
                if rows.row_data(index).as_ref() != Some(&display) {
                    rows.set_row_data(index, display);
                }
            }
        }
        _ => header.set_displays(ModelRc::new(VecModel::from(displays))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::test_support::{display, state};

    #[test]
    fn hdr_displays_come_first_and_the_rest_is_counted() {
        let mut state = state(true);
        state.displays = vec![
            display("A", None),
            display("B", Some(false)),
            display("C", None),
            display("D", Some(true)),
        ];

        let (shown, more) = select(&state);

        let shown: Vec<_> = shown
            .iter()
            .map(|display| (display.name.as_str(), display.hdr, display.on))
            .collect();
        assert_eq!(
            shown,
            [("B", true, false), ("D", true, true), ("A", false, false)]
        );
        assert_eq!(more, 1);
    }

    #[test]
    fn a_display_that_does_not_tell_its_mode_is_like_the_others() {
        let mut silent = display("A", Some(false));
        silent.hdr_on = None;
        assert!(is_on(&silent, true));
        assert!(!is_on(&silent, false));
    }

    #[test]
    fn monitors_have_their_real_shape_unless_it_is_unknown_or_extreme() {
        let aspect_of = |hdr_on: Option<bool>, resolution: Option<(u32, u32)>| {
            aspect(&DisplayState {
                resolution: resolution.map(|(width, height)| Resolution { width, height }),
                ..display("A", hdr_on)
            })
        };
        for (hdr_on, resolution, expected) in [
            (Some(true), Some((3440, 1440)), 3440.0 / 1440.0),
            (Some(true), None, STANDARD_ASPECT),
            (Some(true), Some((2160, 3840)), 1.5),
            (None, Some((1080, 1920)), 1080.0 / 1920.0),
            (None, Some((9000, 1000)), 4.0),
        ] {
            let difference = aspect_of(hdr_on, resolution) - expected;
            assert!(difference.abs() < 0.001, "{resolution:?}");
        }
    }
}
