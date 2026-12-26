//! Sets of icons. All of them are drawn from the same files (Lucide, ISC): thinner and thicker
//! lines, or shapes with a light filling. The usual set is compiled into the window, so
//! nothing here runs until another one is chosen.
use super::Icons;
use medalcraft_core::look::IconSet;
use slint::Image;

type Set = for<'a> fn(&Icons<'a>, Image);

const ALL: [(Set, &str); 89] = [
    (
        |i, p| i.set_house(p),
        include_str!("../../ui/icons/house.svg"),
    ),
    (
        |i, p| i.set_clapperboard(p),
        include_str!("../../ui/icons/clapperboard.svg"),
    ),
    (
        |i, p| i.set_scissors(p),
        include_str!("../../ui/icons/scissors.svg"),
    ),
    (
        |i, p| i.set_users(p),
        include_str!("../../ui/icons/users.svg"),
    ),
    (
        |i, p| i.set_settings(p),
        include_str!("../../ui/icons/settings.svg"),
    ),
    (
        |i, p| i.set_bell(p),
        include_str!("../../ui/icons/bell.svg"),
    ),
    (
        |i, p| i.set_megaphone(p),
        include_str!("../../ui/icons/megaphone.svg"),
    ),
    (
        |i, p| i.set_search(p),
        include_str!("../../ui/icons/search.svg"),
    ),
    (
        |i, p| i.set_arrow_left(p),
        include_str!("../../ui/icons/arrow-left.svg"),
    ),
    (
        |i, p| i.set_arrow_right(p),
        include_str!("../../ui/icons/arrow-right.svg"),
    ),
    (
        |i, p| i.set_gamepad_2(p),
        include_str!("../../ui/icons/gamepad-2.svg"),
    ),
    (
        |i, p| i.set_layout_grid(p),
        include_str!("../../ui/icons/layout-grid.svg"),
    ),
    (
        |i, p| i.set_list(p),
        include_str!("../../ui/icons/list.svg"),
    ),
    (
        |i, p| i.set_file_pen(p),
        include_str!("../../ui/icons/file-pen.svg"),
    ),
    (
        |i, p| i.set_trash_2(p),
        include_str!("../../ui/icons/trash-2.svg"),
    ),
    (
        |i, p| i.set_star(p),
        include_str!("../../ui/icons/star.svg"),
    ),
    (
        |i, p| i.set_globe(p),
        include_str!("../../ui/icons/globe.svg"),
    ),
    (
        |i, p| i.set_folder(p),
        include_str!("../../ui/icons/folder.svg"),
    ),
    (
        |i, p| i.set_folder_plus(p),
        include_str!("../../ui/icons/folder-plus.svg"),
    ),
    (
        |i, p| i.set_folder_open(p),
        include_str!("../../ui/icons/folder-open.svg"),
    ),
    (
        |i, p| i.set_minus(p),
        include_str!("../../ui/icons/minus.svg"),
    ),
    (
        |i, p| i.set_plus(p),
        include_str!("../../ui/icons/plus.svg"),
    ),
    (
        |i, p| i.set_monitor(p),
        include_str!("../../ui/icons/monitor.svg"),
    ),
    (
        |i, p| i.set_cloud_upload(p),
        include_str!("../../ui/icons/cloud-upload.svg"),
    ),
    (
        |i, p| i.set_cloud(p),
        include_str!("../../ui/icons/cloud.svg"),
    ),
    (
        |i, p| i.set_cloud_check(p),
        include_str!("../../ui/icons/cloud-check.svg"),
    ),
    (
        |i, p| i.set_link(p),
        include_str!("../../ui/icons/link.svg"),
    ),
    (
        |i, p| i.set_copy(p),
        include_str!("../../ui/icons/copy.svg"),
    ),
    (
        |i, p| i.set_share_2(p),
        include_str!("../../ui/icons/share-2.svg"),
    ),
    (
        |i, p| i.set_heart(p),
        include_str!("../../ui/icons/heart.svg"),
    ),
    (
        |i, p| i.set_message_circle(p),
        include_str!("../../ui/icons/message-circle.svg"),
    ),
    (
        |i, p| i.set_bookmark(p),
        include_str!("../../ui/icons/bookmark.svg"),
    ),
    (
        |i, p| i.set_square_fill(p),
        include_str!("../../ui/icons/square-fill.svg"),
    ),
    (
        |i, p| i.set_camera(p),
        include_str!("../../ui/icons/camera.svg"),
    ),
    (
        |i, p| i.set_play(p),
        include_str!("../../ui/icons/play.svg"),
    ),
    (
        |i, p| i.set_pause(p),
        include_str!("../../ui/icons/pause.svg"),
    ),
    (
        |i, p| i.set_volume_2(p),
        include_str!("../../ui/icons/volume-2.svg"),
    ),
    (
        |i, p| i.set_volume_x(p),
        include_str!("../../ui/icons/volume-x.svg"),
    ),
    (
        |i, p| i.set_maximize(p),
        include_str!("../../ui/icons/maximize.svg"),
    ),
    (
        |i, p| i.set_minimize(p),
        include_str!("../../ui/icons/minimize.svg"),
    ),
    (
        |i, p| i.set_step_back(p),
        include_str!("../../ui/icons/step-back.svg"),
    ),
    (
        |i, p| i.set_step_forward(p),
        include_str!("../../ui/icons/step-forward.svg"),
    ),
    (
        |i, p| i.set_chevron_down(p),
        include_str!("../../ui/icons/chevron-down.svg"),
    ),
    (
        |i, p| i.set_chevron_left(p),
        include_str!("../../ui/icons/chevron-left.svg"),
    ),
    (
        |i, p| i.set_chevron_right(p),
        include_str!("../../ui/icons/chevron-right.svg"),
    ),
    (
        |i, p| i.set_check(p),
        include_str!("../../ui/icons/check.svg"),
    ),
    (|i, p| i.set_x(p), include_str!("../../ui/icons/x.svg")),
    (
        |i, p| i.set_ellipsis_vertical(p),
        include_str!("../../ui/icons/ellipsis-vertical.svg"),
    ),
    (
        |i, p| i.set_pencil(p),
        include_str!("../../ui/icons/pencil.svg"),
    ),
    (
        |i, p| i.set_calendar(p),
        include_str!("../../ui/icons/calendar.svg"),
    ),
    (
        |i, p| i.set_arrow_up_down(p),
        include_str!("../../ui/icons/arrow-up-down.svg"),
    ),
    (
        |i, p| i.set_hard_drive(p),
        include_str!("../../ui/icons/hard-drive.svg"),
    ),
    (
        |i, p| i.set_headphones(p),
        include_str!("../../ui/icons/headphones.svg"),
    ),
    (
        |i, p| i.set_music(p),
        include_str!("../../ui/icons/music.svg"),
    ),
    (|i, p| i.set_mic(p), include_str!("../../ui/icons/mic.svg")),
    (
        |i, p| i.set_type(p),
        include_str!("../../ui/icons/type.svg"),
    ),
    (
        |i, p| i.set_crop(p),
        include_str!("../../ui/icons/crop.svg"),
    ),
    (
        |i, p| i.set_sliders_horizontal(p),
        include_str!("../../ui/icons/sliders-horizontal.svg"),
    ),
    (
        |i, p| i.set_undo_2(p),
        include_str!("../../ui/icons/undo-2.svg"),
    ),
    (
        |i, p| i.set_redo_2(p),
        include_str!("../../ui/icons/redo-2.svg"),
    ),
    (
        |i, p| i.set_send(p),
        include_str!("../../ui/icons/send.svg"),
    ),
    (
        |i, p| i.set_user_plus(p),
        include_str!("../../ui/icons/user-plus.svg"),
    ),
    (
        |i, p| i.set_user_check(p),
        include_str!("../../ui/icons/user-check.svg"),
    ),
    (
        |i, p| i.set_clock(p),
        include_str!("../../ui/icons/clock.svg"),
    ),
    (
        |i, p| i.set_keyboard(p),
        include_str!("../../ui/icons/keyboard.svg"),
    ),
    (
        |i, p| i.set_video(p),
        include_str!("../../ui/icons/video.svg"),
    ),
    (
        |i, p| i.set_palette(p),
        include_str!("../../ui/icons/palette.svg"),
    ),
    (
        |i, p| i.set_triangle_alert(p),
        include_str!("../../ui/icons/triangle-alert.svg"),
    ),
    (
        |i, p| i.set_refresh_cw(p),
        include_str!("../../ui/icons/refresh-cw.svg"),
    ),
    (
        |i, p| i.set_upload(p),
        include_str!("../../ui/icons/upload.svg"),
    ),
    (
        |i, p| i.set_flask_conical(p),
        include_str!("../../ui/icons/flask-conical.svg"),
    ),
    (
        |i, p| i.set_gauge(p),
        include_str!("../../ui/icons/gauge.svg"),
    ),
    (
        |i, p| i.set_film(p),
        include_str!("../../ui/icons/film.svg"),
    ),
    (
        |i, p| i.set_zoom_in(p),
        include_str!("../../ui/icons/zoom-in.svg"),
    ),
    (
        |i, p| i.set_zoom_out(p),
        include_str!("../../ui/icons/zoom-out.svg"),
    ),
    (
        |i, p| i.set_log_out(p),
        include_str!("../../ui/icons/log-out.svg"),
    ),
    (
        |i, p| i.set_circle(p),
        include_str!("../../ui/icons/circle.svg"),
    ),
    (
        |i, p| i.set_panel_left(p),
        include_str!("../../ui/icons/panel-left.svg"),
    ),
    (
        |i, p| i.set_play_fill(p),
        include_str!("../../ui/icons/play-fill.svg"),
    ),
    (
        |i, p| i.set_pause_fill(p),
        include_str!("../../ui/icons/pause-fill.svg"),
    ),
    (
        |i, p| i.set_star_fill(p),
        include_str!("../../ui/icons/star-fill.svg"),
    ),
    (
        |i, p| i.set_heart_fill(p),
        include_str!("../../ui/icons/heart-fill.svg"),
    ),
    (
        |i, p| i.set_bookmark_fill(p),
        include_str!("../../ui/icons/bookmark-fill.svg"),
    ),
    (
        |i, p| i.set_game_s9(p),
        include_str!("../../ui/icons/game-s9.svg"),
    ),
    (
        |i, p| i.set_game_gt(p),
        include_str!("../../ui/icons/game-gt.svg"),
    ),
    (
        |i, p| i.set_game_rdz(p),
        include_str!("../../ui/icons/game-rdz.svg"),
    ),
    (
        |i, p| i.set_game_klo(p),
        include_str!("../../ui/icons/game-klo.svg"),
    ),
    (
        |i, p| i.set_game_pol(p),
        include_str!("../../ui/icons/game-pol.svg"),
    ),
    (
        |i, p| i.set_game_wie(p),
        include_str!("../../ui/icons/game-wie.svg"),
    ),
];

/// How much of the colour a filled shape of the two-tone set has
const FILLING: &str = " fill=\"#fff\" fill-opacity=\".3\"";

fn drawn(svg: &str, set: IconSet) -> String {
    let lines =
        |width: &str| svg.replace("stroke-width=\"2\"", &format!("stroke-width=\"{width}\""));
    match set {
        IconSet::Line => svg.into(),
        IconSet::Thin => lines("1.25"),
        IconSet::Bold => lines("2.75"),
        IconSet::Duotone => filled(svg),
    }
}

/// Only closed shapes: a filled corner of a line would be a stain.
fn filled(svg: &str) -> String {
    // Stars, hearts and buttons of a player are full in every set.
    if !svg.contains(" fill=\"none\"") {
        return svg.into();
    }
    let mut parts = svg.split('<');
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push('<');
        let name = part.split([' ', '/', '>']).next().unwrap_or_default();
        let path = part
            .split_once(" d=\"")
            .and_then(|(_, d)| d.split('"').next());
        let closed = match name {
            "circle" | "rect" | "ellipse" | "polygon" => true,
            "path" => path.is_some_and(|d| d.trim_end().ends_with(['z', 'Z'])),
            _ => false,
        };
        out.push_str(name);
        if closed && !part.contains("fill=") {
            out.push_str(FILLING);
        }
        out.push_str(&part[name.len()..]);
    }
    out
}

pub fn choose(icons: &Icons, set: IconSet) {
    for (put, svg) in ALL {
        match Image::load_from_svg_data(drawn(svg, set).as_bytes()) {
            Ok(image) => put(icons, image),
            Err(_) => tracing::warn!("an icon cannot be drawn"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_of_the_window_is_in_every_set() {
        let file = include_str!("../../ui/icons.slint");
        let names = file.matches("in property <image>").count();
        assert_eq!(names - 1, ALL.len(), "all but the empty one");
        for (_, svg) in ALL {
            for set in IconSet::ALL {
                let svg = drawn(svg, *set);
                let image = Image::load_from_svg_data(svg.as_bytes()).expect("a picture");
                assert_eq!((image.size().width, image.size().height), (24, 24), "{svg}");
            }
        }
        let changed = |set| {
            ALL.iter()
                .filter(|(_, svg)| drawn(svg, set) != **svg)
                .count()
        };
        assert!(changed(IconSet::Thin) == changed(IconSet::Bold));
        assert!(changed(IconSet::Thin) > ALL.len() - 8);
        assert!(changed(IconSet::Duotone) > ALL.len() / 3);
        assert_eq!(changed(IconSet::Line), 0);
    }

    #[test]
    fn only_closed_shapes_are_filled() {
        let svg = "<svg fill=\"none\"><path d=\"M1 1h2\" /> <path d=\"M1 1h2v2z\" /><circle r=\".5\" fill=\"#fff\" /></svg>";
        assert_eq!(filled(svg).matches("fill-opacity").count(), 1);
        assert!(filled(svg).contains("<path fill=\"#fff\" fill-opacity=\".3\" d=\"M1 1h2v2z\""));
    }
}
