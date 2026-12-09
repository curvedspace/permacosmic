// SPDX-License-Identifier: MPL-2.0

//! The form for adding or editing a journal entry, shown in the context drawer.

use super::form::{PlantingChoice, PlantingPicker, field, parse_date};
use crate::fl;
use crate::homestead::Area;
use crate::journal::{EntryKind, JournalEntry, NewPhoto, PhotoId, YieldUnit, format_amount};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, icon, image::Handle, text_editor, tooltip};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub enum Message {
    Date(String),
    Today,
    Kind(usize),
    Area(usize),
    Planting(usize),
    Amount(String),
    Unit(usize),
    Text(text_editor::Action),
    AddPhotos,
    PhotosChosen(Result<Vec<NewPhoto>, String>),
    PhotoLoaded(PhotoId, Vec<u8>),
    RemovePhoto(usize),
    Save,
    Cancel,
    Delete,
}

/// What the journal page should do in response to an editor message.
pub enum Output {
    None,
    ChoosePhotos,
    Save(JournalEntry, Vec<NewPhoto>),
    Cancel,
    Delete(i64),
}

enum PhotoSource {
    Saved(PhotoId),
    New(NewPhoto),
}

struct Photo {
    source: PhotoSource,
    /// A thumbnail until the full photo has loaded.
    handle: Option<Handle>,
}

pub struct JournalEditor {
    entry: JournalEntry,
    date: String,
    kind: usize,
    picker: PlantingPicker,
    amount: String,
    unit: usize,
    text: text_editor::Content,
    photos: Vec<Photo>,
    choosing_photos: bool,
    kind_options: Vec<String>,
    unit_options: Vec<String>,
    error: Option<String>,
}

impl JournalEditor {
    pub fn new(
        entry: &JournalEntry,
        areas: &[Area],
        plantings: Vec<PlantingChoice>,
        thumbnails: &HashMap<PhotoId, Handle>,
    ) -> Self {
        Self {
            date: entry.date.to_string(),
            kind: EntryKind::ALL
                .iter()
                .position(|k| *k == entry.kind)
                .unwrap_or(0),
            picker: PlantingPicker::new(areas, plantings, entry.area_id, entry.planting_id),
            amount: entry.amount.map_or_else(String::new, format_amount),
            unit: YieldUnit::ALL
                .iter()
                .position(|u| *u == entry.unit)
                .unwrap_or(0),
            text: text_editor::Content::with_text(&entry.text),
            photos: entry
                .photos
                .iter()
                .map(|&id| Photo {
                    source: PhotoSource::Saved(id),
                    handle: thumbnails.get(&id).cloned(),
                })
                .collect(),
            choosing_photos: false,
            kind_options: EntryKind::ALL.iter().map(|k| k.label()).collect(),
            unit_options: YieldUnit::ALL.iter().map(|u| u.label()).collect(),
            error: None,
            entry: entry.clone(),
        }
    }

    pub fn is_new(&self) -> bool {
        self.entry.id == 0
    }

    /// The area, planting and plant the entry is linked to.
    #[cfg(test)]
    pub fn link(&self) -> (Option<i64>, Option<i64>, Option<i64>) {
        let plant_id = self
            .picker
            .planting()
            .map(|p| p.plant_id)
            .or(self.entry.plant_id);
        (self.picker.area_id(), self.picker.planting_id(), plant_id)
    }

    fn kind(&self) -> EntryKind {
        EntryKind::ALL[self.kind]
    }

    pub fn update(&mut self, message: Message) -> Output {
        match message {
            Message::Date(date) => self.date = date,
            Message::Today => self.date = jiff::ZonedDateTime::now().date().to_string(),
            Message::Kind(index) => self.kind = index,
            Message::Area(index) => self.picker.select_area(index),
            Message::Planting(index) => self.picker.select_planting(index),
            Message::Amount(amount) => self.amount = amount,
            Message::Unit(index) => self.unit = index,
            Message::Text(action) => self.text.perform(action),
            Message::AddPhotos => {
                self.choosing_photos = true;
                return Output::ChoosePhotos;
            }
            Message::PhotosChosen(result) => {
                self.choosing_photos = false;
                match result {
                    Ok(photos) => {
                        self.photos.extend(photos.into_iter().map(|photo| Photo {
                            handle: Some(Handle::from_bytes(photo.data.clone())),
                            source: PhotoSource::New(photo),
                        }));
                    }
                    Err(why) => self.error = Some(why),
                }
            }
            Message::PhotoLoaded(id, data) => {
                if let Some(photo) = self
                    .photos
                    .iter_mut()
                    .find(|p| matches!(p.source, PhotoSource::Saved(saved) if saved == id))
                {
                    photo.handle = Some(Handle::from_bytes(data));
                }
            }
            Message::RemovePhoto(index) => {
                if index < self.photos.len() {
                    self.photos.remove(index);
                }
            }
            Message::Save => match self.build() {
                Ok((entry, photos)) => return Output::Save(entry, photos),
                Err(why) => self.error = Some(why),
            },
            Message::Cancel => return Output::Cancel,
            Message::Delete => {
                if !self.is_new() {
                    return Output::Delete(self.entry.id);
                }
            }
        }
        Output::None
    }

    fn build(&self) -> Result<(JournalEntry, Vec<NewPhoto>), String> {
        let date = parse_date(&self.date)
            .ok()
            .flatten()
            .ok_or_else(|| fl!("journal-error-date"))?;

        let kind = self.kind();
        let amount = if kind == EntryKind::Harvest {
            parse_amount(&self.amount).map_err(|()| fl!("journal-error-amount"))?
        } else {
            None
        };

        let text = self.text.text().trim().to_string();
        if text.is_empty() && self.photos.is_empty() && amount.is_none() {
            return Err(fl!("journal-error-empty"));
        }

        // A linked planting determines the plant. Without one, keep the plant only if
        // the entry wasn't linked to a planting before, i.e. it outlived its planting.
        let planting_id = self.picker.planting_id();
        let plant_id = match self.picker.planting() {
            Some(planting) => Some(planting.plant_id),
            None if self.entry.planting_id.is_none() => self.entry.plant_id,
            None => None,
        };

        let mut saved = Vec::new();
        let mut new = Vec::new();
        for photo in &self.photos {
            match &photo.source {
                PhotoSource::Saved(id) => saved.push(*id),
                PhotoSource::New(photo) => new.push(photo.clone()),
            }
        }

        Ok((
            JournalEntry {
                date,
                kind,
                text,
                area_id: self.picker.area_id(),
                planting_id,
                plant_id,
                amount,
                unit: YieldUnit::ALL[self.unit],
                photos: saved,
                ..self.entry.clone()
            },
            new,
        ))
    }

    pub fn view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let mut content = widget::column::with_capacity(10).spacing(spacing.space_m);
        if let Some(why) = &self.error {
            content =
                content.push(widget::text::body(why.as_str()).class(cosmic::theme::Text::Accent));
        }

        content = content.push(
            widget::row::with_capacity(2)
                .spacing(spacing.space_s)
                .align_y(Alignment::End)
                .push(field(
                    fl!("journal-date"),
                    widget::row::with_capacity(2)
                        .spacing(spacing.space_xs)
                        .align_y(Alignment::Center)
                        .push(
                            widget::text_input("", &self.date)
                                .on_input(Message::Date)
                                .width(Length::Fixed(130.0)),
                        )
                        .push(
                            widget::button::standard(fl!("calendar-today"))
                                .on_press(Message::Today),
                        ),
                ))
                .push(field(
                    fl!("journal-kind"),
                    widget::dropdown(&self.kind_options, Some(self.kind), Message::Kind),
                )),
        );

        if self.kind() == EntryKind::Harvest {
            content = content.push(
                widget::row::with_capacity(2)
                    .spacing(spacing.space_s)
                    .push(field(
                        fl!("journal-amount"),
                        widget::text_input("", &self.amount)
                            .on_input(Message::Amount)
                            .width(Length::Fixed(130.0)),
                    ))
                    .push(field(
                        fl!("journal-unit"),
                        widget::dropdown(&self.unit_options, Some(self.unit), Message::Unit),
                    )),
            );
        }

        let [area, planting] = self.picker.view(Message::Area, Message::Planting);
        content
            .push(area)
            .push(planting)
            .push(field(
                fl!("journal-text"),
                text_editor::text_editor(&self.text)
                    .on_action(Message::Text)
                    .height(Length::Fixed(160.0)),
            ))
            .push(self.photos_view())
            .into()
    }

    fn photos_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut column = widget::column::with_capacity(self.photos.len() + 2)
            .spacing(spacing.space_s)
            .push(widget::text::caption(fl!("journal-photos")));

        for (index, photo) in self.photos.iter().enumerate() {
            let image: Element<_> = match &photo.handle {
                Some(handle) => widget::image(handle.clone()).width(Length::Fill).into(),
                None => widget::text::caption(fl!("journal-photo-loading")).into(),
            };
            column = column.push(
                widget::row::with_capacity(2)
                    .spacing(spacing.space_xs)
                    .push(image)
                    .push(tooltip(
                        widget::button::icon(icon::from_name("edit-delete-symbolic"))
                            .on_press(Message::RemovePhoto(index)),
                        widget::text::body(fl!("journal-photo-remove")),
                        tooltip::Position::Left,
                    )),
            );
        }

        column
            .push(
                widget::button::standard(fl!("journal-add-photos"))
                    .leading_icon(icon::from_name("list-add-symbolic"))
                    .on_press_maybe((!self.choosing_photos).then_some(Message::AddPhotos)),
            )
            .into()
    }

    /// Buttons shown at the bottom of the drawer.
    pub fn footer(&self) -> Element<'_, Message> {
        let mut row = widget::row::with_capacity(4)
            .spacing(cosmic::theme::spacing().space_xs)
            .align_y(Alignment::Center);
        if !self.is_new() {
            row = row
                .push(widget::button::destructive(fl!("journal-delete")).on_press(Message::Delete));
        }
        row.push(widget::space::horizontal())
            .push(widget::button::standard(fl!("cancel")).on_press(Message::Cancel))
            .push(widget::button::suggested(fl!("save")).on_press(Message::Save))
            .into()
    }
}

/// Parses an optional positive amount, accepting a decimal comma.
fn parse_amount(value: &str) -> Result<Option<f64>, ()> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    match value.replace(',', ".").parse::<f64>() {
        Ok(amount) if amount.is_finite() && amount > 0.0 => Ok(Some(amount)),
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::form::tests::{areas, plantings};
    use jiff::civil::date;

    fn editor(entry: &JournalEntry) -> JournalEditor {
        JournalEditor::new(entry, &areas(), plantings(), &HashMap::new())
    }

    #[test]
    fn editing_round_trips_an_entry() {
        let mut entry = JournalEntry::new(date(2026, 8, 3));
        entry.id = 7;
        entry.kind = EntryKind::Harvest;
        entry.text = "Ripe at last.".into();
        entry.area_id = Some(2);
        entry.planting_id = Some(20);
        entry.plant_id = Some(200);
        entry.amount = Some(1.25);
        entry.unit = YieldUnit::Kilograms;
        entry.photos = vec![5, 6];

        let (built, new) = editor(&entry).build().unwrap();
        assert_eq!(built, entry);
        assert!(new.is_empty());
    }

    #[test]
    fn the_planting_sets_the_plant() {
        let mut editor = editor(&JournalEntry::new(date(2026, 8, 3)));
        editor.text = text_editor::Content::with_text("Flowering");
        editor.update(Message::Planting(1));
        let (entry, _) = editor.build().unwrap();
        assert_eq!(
            (entry.area_id, entry.planting_id, entry.plant_id),
            (Some(1), Some(10), Some(100))
        );

        // An entry whose planting was removed keeps its plant.
        let mut orphan = JournalEntry::new(date(2026, 8, 3));
        orphan.text = "Old harvest".into();
        orphan.plant_id = Some(300);
        let (entry, _) = self::editor(&orphan).build().unwrap();
        assert_eq!(entry.plant_id, Some(300));
    }

    #[test]
    fn amounts_only_count_for_harvests() {
        let mut editor = editor(&JournalEntry::new(date(2026, 8, 3)));
        editor.amount = "2,5".into();
        assert!(
            editor.build().is_err(),
            "an observation with no text is empty"
        );

        editor.update(Message::Kind(1));
        let (entry, _) = editor.build().unwrap();
        assert_eq!(entry.amount, Some(2.5));

        editor.amount = "-1".into();
        assert!(editor.build().is_err());
    }

    #[test]
    fn new_photos_follow_saved_ones() {
        let mut entry = JournalEntry::new(date(2026, 8, 3));
        entry.photos = vec![1, 2];
        let mut editor = editor(&entry);
        editor.update(Message::PhotosChosen(Ok(vec![NewPhoto {
            data: vec![9],
            thumbnail: vec![9],
        }])));
        editor.update(Message::RemovePhoto(0));
        let (entry, new) = editor.build().unwrap();
        assert_eq!(entry.photos, vec![2]);
        assert_eq!(new.len(), 1);
    }

    #[test]
    fn dates_are_required() {
        let mut editor = editor(&JournalEntry::new(date(2026, 8, 3)));
        editor.text = text_editor::Content::with_text("Note");
        editor.date = String::new();
        assert!(editor.build().is_err());
    }
}
