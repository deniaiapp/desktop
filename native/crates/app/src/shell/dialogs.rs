//! The sidebar's dialogs: a chat's details, a new folder, and deleting
//! everything.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    WindowExt as _,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::*;
use serde_json::json;

use crate::i18n::tr;
use crate::palette::Palette;
use crate::store::{Store, StoreEvent, store};
use crate::ui::{self, ButtonExt as _, Kind, Scale};

/// A text field of a dialog.
pub fn text_input(
    value: impl Into<SharedString>,
    placeholder: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let (value, placeholder) = (value.into(), placeholder.into());
    cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(value)
            .placeholder(placeholder)
    })
}

/// `Work, Ideas` → the tags, without blanks and repeats.
fn parse_tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text.split([',', '、']).map(str::trim) {
        if !tag.is_empty() && !tags.iter().any(|known| known == tag) {
            tags.push(tag.to_string());
        }
    }
    tags
}

pub fn chat_details(id: &str, window: &mut Window, cx: &mut App) {
    let Some(chat) = store(cx).read(cx).chat(id).cloned() else {
        return;
    };
    let title = text_input(chat.title.unwrap_or_default(), "", window, cx);
    let folder = text_input(chat.folder.unwrap_or_default(), tr("e.g. Work"), window, cx);
    let tags = text_input(chat.tags.join(", "), tr("Comma-separated tags"), window, cx);
    title.update(cx, |input, cx| input.focus(window, cx));
    let id = chat.id;
    window.open_dialog(cx, move |host, window, cx| {
        let p = Palette::current(cx);
        let pinned = store(cx).read(cx).chat(&id).is_some_and(|chat| chat.pinned);
        let (pin_id, save_id) = (id.clone(), id.clone());
        let (save_title, save_folder, save_tags) = (title.clone(), folder.clone(), tags.clone());
        let body = v_flex()
            .gap_4()
            .child(ui::field(
                tr("Title"),
                ui::input(&title, tr("Chat title"), window, cx),
                None,
                p,
            ))
            .child(ui::field(
                tr("Folder"),
                ui::input(&folder, tr("Folder"), window, cx),
                None,
                p,
            ))
            .child(ui::field(
                tr("Tags"),
                ui::input(&tags, tr("Tags"), window, cx),
                None,
                p,
            ))
            .child(
                ui::button(
                    "details-pin",
                    if pinned {
                        Kind::Secondary
                    } else {
                        Kind::Outline
                    },
                    Scale::Normal,
                    Some(Lucide::Pin),
                    if pinned {
                        tr("Pinned")
                    } else {
                        tr("Pin this chat")
                    },
                    cx,
                )
                .w_full()
                .on_click(move |_, window, cx| {
                    update_chat(&pin_id, json!({ "pinned": !pinned }), window, cx)
                }),
            );
        let save = ui::button(
            "details-save",
            Kind::Primary,
            Scale::Normal,
            None,
            tr("Save"),
            cx,
        )
        .on_click(move |_, window, cx| {
            let folder = save_folder.read(cx).value().trim().to_string();
            let patch = json!({
                "title": save_title.read(cx).value().trim(),
                "folder": (!folder.is_empty()).then_some(folder),
                "tags": parse_tags(&save_tags.read(cx).value()),
            });
            window.close_dialog(cx);
            update_chat(&save_id, patch, window, cx);
        });
        ui::dialog(
            host,
            tr("Chat Details"),
            None,
            Some(body.into_any_element()),
            vec![ui::cancel_button(cx), save.into_any_element()],
            cx,
        )
    });
}

/// Changes a chat here at once and on the server; the list reloads after.
pub fn update_chat(id: &str, patch: serde_json::Value, window: &mut Window, cx: &mut App) {
    let id = id.to_string();
    store(cx).update(cx, |store, cx| store.update_chat(&id, patch, window, cx));
}

pub fn delete_chat(id: &str, window: &mut Window, cx: &mut App) {
    let id = id.to_string();
    store(cx).update(cx, |store, cx| store.delete_chat(id, window, cx));
}

pub fn new_folder(window: &mut Window, cx: &mut App) {
    let name = text_input("", tr("e.g. Work"), window, cx);
    name.update(cx, |input, cx| input.focus(window, cx));
    // Enter creates it as well.
    let subscription = window.subscribe(&name, cx, |input, event, window, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            create_folder(&input, window, cx);
        }
    });
    window.open_dialog(cx, move |host, window, cx| {
        let _ = &subscription;
        let p = Palette::current(cx);
        let create_name = name.clone();
        let empty = name.read(cx).value().trim().is_empty();
        ui::dialog(
            host,
            tr("New Folder"),
            None,
            Some(
                ui::field(
                    tr("Folder name"),
                    ui::input(&name, tr("Folder name"), window, cx),
                    None,
                    p,
                )
                .into_any_element(),
            ),
            vec![
                ui::cancel_button(cx),
                ui::button(
                    "folder-create",
                    Kind::Primary,
                    Scale::Normal,
                    None,
                    tr("Create"),
                    cx,
                )
                .off(empty)
                .on_click(move |_, window, cx| create_folder(&create_name, window, cx))
                .into_any_element(),
            ],
            cx,
        )
    });
}

fn create_folder(input: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    let name = input.read(cx).value().trim().to_string();
    if name.is_empty() {
        return;
    }
    let taken = folders(store(cx).read(cx), cx)
        .iter()
        .any(|folder| folder.to_lowercase() == name.to_lowercase());
    if !taken {
        crate::desktop::update_settings(cx, |settings| settings.chat_folders.push(name));
    }
    window.close_dialog(cx);
}

/// Folder names: those made here and those chats are in.
pub fn folders(store: &Store, cx: &App) -> Vec<String> {
    let mut folders = crate::desktop::settings(cx).chat_folders;
    for chat in &store.chats {
        if let Some(folder) = chat.folder.as_deref().map(str::trim)
            && !folder.is_empty()
            && !folders
                .iter()
                .any(|known| known.to_lowercase() == folder.to_lowercase())
        {
            folders.push(folder.to_string());
        }
    }
    folders.sort_by_key(|folder| folder.to_lowercase());
    folders
}

pub fn delete_everything(window: &mut Window, cx: &mut App) {
    ui::confirm(
        tr("Delete all conversations with Deni AI?"),
        tr(
            "This will permanently remove every chat in your history. This action cannot be undone.",
        ),
        tr("Delete all chats"),
        |window, cx| {
            store(cx).update(cx, |_, cx| {
                let api = crate::store::api(cx);
                crate::store::request(
                    window,
                    cx,
                    async move { api.delete_all_chats().await },
                    |store, result, window, cx| match result {
                        Ok(_) => {
                            store.chats.clear();
                            cx.emit(StoreEvent::ChatsDeleted(None));
                            cx.notify();
                            ui::success(tr("All conversations have been deleted."), window, cx);
                        }
                        Err(_) => ui::error(
                            tr("Failed to delete conversations. Please try again."),
                            window,
                            cx,
                        ),
                    },
                );
            });
        },
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::parse_tags;

    #[test]
    fn tags_are_trimmed_and_unique() {
        assert_eq!(parse_tags(" a, b ,, a、c"), ["a", "b", "c"]);
        assert!(parse_tags(" , ").is_empty());
    }
}
