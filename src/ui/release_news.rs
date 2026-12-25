//! "New release from …" on Home, as Spotify's own Home announces one: the
//! artist, the cover, and buttons to play or save it. A wide window shows
//! the newest few side by side.

use std::sync::Arc;

use egui::{Align, Color32, CursorIcon, Rect, Sense, Vec2, pos2, vec2};

use super::widgets;
use crate::api::models::{join_names, pick_image};
use crate::app::App;
use crate::i18n::gettext;
use crate::model::{Action, Page};
use crate::new_releases::ArtistRelease;
use crate::theme::{self, Icon};

const AVATAR: f32 = 42.0;
const COVER: f32 = 168.0;
const GAP: f32 = 14.0;
const HEIGHT: f32 = AVATAR + GAP + COVER;
const BUTTON: f32 = 36.0;
/// Between two announcements.
const SPACE: f32 = 24.0;
const NARROWEST: f32 = 370.0;
const WIDEST: f32 = 520.0;
/// More than this is the New releases shelf's job.
const MOST: usize = 3;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let width = ui.available_width();
    let columns = (((width + SPACE) / (NARROWEST + SPACE)) as usize).clamp(1, MOST);
    let news: Vec<ArtistRelease> = app
        .home
        .release_news
        .iter()
        .take(columns)
        .cloned()
        .collect();
    if news.is_empty() {
        return;
    }
    let gaps = SPACE * (columns - 1) as f32;
    let card = ((width - gaps) / columns as f32).min(WIDEST);
    let (row, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    for (index, release) in news.iter().enumerate() {
        let left = row.left() + index as f32 * (card + SPACE);
        let rect = Rect::from_min_size(pos2(left, row.top()), vec2(card, HEIGHT));
        announcement(app, ui, release, rect);
    }
    ui.add_space(20.0);
}

/// Paints `galley` in the column `width` wide from `left`, whichever side its
/// script starts on, and returns the rect it takes.
fn paint(
    ui: &egui::Ui,
    galley: Arc<egui::Galley>,
    left: f32,
    top: f32,
    width: f32,
    color: Color32,
) -> Rect {
    let size = galley.size();
    let (x, start) = match galley.job.halign {
        Align::RIGHT => (left + width, left + width - size.x),
        Align::Center => (left + width / 2.0, left + (width - size.x) / 2.0),
        _ => (left, left),
    };
    ui.painter().galley(pos2(x, top), galley, color);
    Rect::from_min_size(pos2(start, top), size)
}

fn announcement(app: &mut App, ui: &egui::Ui, news: &ArtistRelease, rect: Rect) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let palette = app.palette;
    let locale = app.locale;
    let album = &news.album;
    let id = ui.make_persistent_id(("release-news", &album.uri));
    let named = |response: &egui::Response, label: String| {
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label.clone())
        });
        theme::focus_ring(ui, response);
    };

    let avatar = Rect::from_min_size(rect.min, Vec2::splat(AVATAR));
    widgets::paint_cover(
        ui,
        &palette,
        pick_image(&news.portrait, app.art_px(AVATAR)),
        avatar,
        AVATAR / 2.0,
        Icon::User,
        Some(app.backend.art()),
    );
    let left = avatar.right() + 12.0;
    let width = rect.right() - left;
    let line = gettext(locale, "New release from");
    let line = widgets::ellipsized(ui, &line, theme::regular(12.5), palette.secondary, width, 1);
    let name = &news.artist.name;
    let name = widgets::ellipsized(ui, name, theme::bold(19.0), palette.text, width, 1);
    let top = avatar.center().y - (line.size().y + name.size().y) / 2.0;
    let line = paint(ui, line, left, top, width, palette.secondary);
    let name = paint(ui, name, left, line.bottom(), width, palette.text);
    if let Some(artist) = &news.artist.id {
        let response = ui
            .interact(
                avatar.union(line).union(name),
                id.with("artist"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand);
        named(&response, news.artist.name.clone());
        if response.clicked() {
            app.actions.push(Action::Open(Page::Artist(artist.clone())));
        }
    }

    let cover = Rect::from_min_size(pos2(rect.left(), avatar.bottom() + GAP), Vec2::splat(COVER));
    let art = pick_image(&album.images, app.art_px(COVER));
    widgets::paint_shadow(ui, &palette, cover, 8.0);
    let loader = Some(app.backend.art());
    widgets::paint_cover(ui, &palette, art, cover, 8.0, Icon::Music, loader);
    let open = ui
        .interact(cover, id.with("cover"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::PointingHand);
    named(&open, album.name.clone());
    widgets::set_album_drag(ui.ctx(), &open, &album.uri, &album.name, art);

    let left = cover.right() + 16.0;
    let width = (rect.right() - left).max(BUTTON * 2.0);
    let by = join_names(album.artists.iter().map(|artist| artist.name.as_str()));
    let kind = format!("{} • {by}", album.kind_label(locale));
    let kind = widgets::ellipsized(ui, &kind, theme::regular(13.0), palette.secondary, width, 1);
    let title = widgets::ellipsized(ui, &album.name, theme::bold(23.0), palette.text, width, 2);
    let height = kind.size().y + 4.0 + title.size().y + 14.0 + BUTTON;
    let top = cover.center().y - height / 2.0;
    let kind = paint(ui, kind, left, top, width, palette.secondary);
    let title = paint(ui, title, left, kind.bottom() + 4.0, width, palette.text);
    let title_response = ui
        .interact(title, id.with("title"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    named(&title_response, album.name.clone());
    if open.clicked() || title_response.clicked() {
        app.actions
            .push(Action::Open(Page::Album(album.id.clone())));
    }

    let context_here = app.playing_context_uri().as_deref() == Some(album.uri.as_str());
    let (icon, tooltip) = if context_here && app.believed_playing() {
        (Icon::PauseFilled, "Pause")
    } else {
        (Icon::PlayFilled, "Play")
    };
    let cell = Rect::from_min_size(pos2(left, title.bottom() + 14.0), Vec2::splat(BUTTON));
    let play = theme::circle_button_in_cell(
        ui,
        id.with("play"),
        cell,
        icon,
        BUTTON,
        palette.text,
        palette.text,
        palette.window,
        &gettext(locale, tooltip),
    );
    if play.clicked() {
        app.actions.push(if context_here {
            Action::TogglePlay
        } else {
            Action::PlayContext {
                uri: album.uri.clone(),
                offset_uri: None,
                offset_index: None,
            }
        });
    }

    let (icon, tooltip, color, hover) = if app.is_saved(&album.uri) == Some(true) {
        (
            Icon::CircleCheck,
            "Remove from Your Library",
            palette.accent,
            palette.accent_hover,
        )
    } else {
        (
            Icon::CirclePlus,
            "Save to Your Library",
            palette.secondary,
            palette.text,
        )
    };
    let save = theme::icon_button_in_cell(
        ui,
        id.with("save"),
        cell.translate(vec2(BUTTON + 10.0, 0.0)),
        icon,
        24.0,
        color,
        hover,
        false,
        &gettext(locale, tooltip),
    );
    if save.clicked() {
        app.actions.push(Action::ToggleSaved(album.uri.clone()));
    }

    fastframe_ui::Menu::new()
        .id(id.with("menu"))
        .show_context(&open, |ui| {
            widgets::context_menu_items(ui, app, &album.uri, &album.name, None);
        });
}
