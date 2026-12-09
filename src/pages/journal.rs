// SPDX-License-Identifier: MPL-2.0

//! The journal page: dated notes, harvests and photos, with yearly harvest totals.

use super::form::{PlantingChoice, long_date, month_title, planting_label};
use super::journal_editor::{self, JournalEditor};
use crate::db::{self, Database};
use crate::fl;
use crate::homestead::Homestead;
use crate::journal::{
    self, EntryKind, HarvestTotal, JournalEntry, NewPhoto, PhotoId, format_amount,
};
use crate::photo;
use crate::plant::Plant;
use cosmic::dialog::file_chooser;
use cosmic::iced::{Alignment, ContentFit, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, icon, image::Handle, tooltip};
use std::collections::HashMap;

/// How many thumbnails an entry shows in the list.
const MAX_THUMBNAILS: usize = 4;

/// The widest the entry list grows, in pixels, so lines of text stay readable.
const MAX_ENTRIES_WIDTH: f32 = 760.0;

/// How much of an entry's text the list shows.
const PREVIEW_CHARS: usize = 280;

type Loaded = (Vec<JournalEntry>, Vec<Plant>, Homestead);

#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<Loaded, String>),
    ThumbnailsLoaded(Result<Vec<(PhotoId, Vec<u8>)>, String>),
    PhotoLoaded(PhotoId, Result<Option<Vec<u8>>, String>),
    Search(String),
    Kind(usize),
    PreviousYear,
    NextYear,
    NewEntry,
    /// Starts an entry about a planting, once fresh data has loaded.
    NewEntryFor(i64),
    Open(i64),
    ConfirmDelete,
    CancelDelete,
    Editor(journal_editor::Message),
}

pub use super::DrawerOutput as Output;

enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct JournalPage {
    db: Option<Database>,
    status: Status,
    entries: Vec<JournalEntry>,
    plants: Vec<Plant>,
    homestead: Homestead,
    thumbnails: HashMap<PhotoId, Handle>,
    query: String,
    /// Dropdown index; 0 means every kind.
    kind: usize,
    kind_options: Vec<String>,
    /// The year whose harvests are added up.
    year: i16,
    editor: Option<JournalEditor>,
    /// A planting to start an entry about after the next load.
    new_entry_for: Option<i64>,
    confirm_delete: Option<i64>,
    error: Option<String>,
}

impl Default for JournalPage {
    fn default() -> Self {
        Self {
            db: None,
            status: Status::Loading,
            entries: Vec::new(),
            plants: Vec::new(),
            homestead: Homestead::default(),
            thumbnails: HashMap::new(),
            query: String::new(),
            kind: 0,
            kind_options: std::iter::once(fl!("journal-kind-all"))
                .chain(EntryKind::ALL.iter().map(|kind| kind.label()))
                .collect(),
            year: jiff::ZonedDateTime::now().date().year(),
            editor: None,
            new_entry_for: None,
            confirm_delete: None,
            error: None,
        }
    }
}

/// Loads everything the page shows.
fn load(db: &Database) -> db::Result<Loaded> {
    Ok((db.journal()?, db.all_plants()?, db.homestead()?))
}

/// Runs a blocking database call off the UI thread.
fn run<T: Send + 'static>(
    db: Database,
    call: impl FnOnce(&Database) -> db::Result<T> + Send + 'static,
    done: impl Fn(Result<T, String>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || call(&db))
                .await
                .map_err(|why| why.to_string())?
                .map_err(|why| why.to_string())
        },
        done,
    )
}

impl JournalPage {
    /// Starts using the opened database and loads the journal from it.
    pub fn set_database(&mut self, db: Database) -> Task<Message> {
        self.db = Some(db);
        self.reload()
    }

    /// Shows that the database couldn't be opened.
    pub fn set_database_error(&mut self, why: String) {
        self.status = Status::Failed(why);
    }

    /// Reloads entries, plants and the homestead, e.g. after they changed elsewhere.
    pub fn reload(&self) -> Task<Message> {
        self.change(|_| Ok(()))
    }

    /// Runs a change on a blocking thread, then reloads everything.
    fn change(
        &self,
        change: impl FnOnce(&Database) -> db::Result<()> + Send + 'static,
    ) -> Task<Message> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        run(
            db,
            |db| {
                change(db)?;
                load(db)
            },
            Message::Loaded,
        )
    }

    /// Loads the thumbnails the list needs that aren't cached yet.
    fn load_thumbnails(&self) -> Task<Message> {
        let Some(db) = self.db.clone() else {
            return Task::none();
        };
        let missing: Vec<PhotoId> = self
            .entries
            .iter()
            .flat_map(|entry| entry.photos.iter().take(MAX_THUMBNAILS))
            .filter(|id| !self.thumbnails.contains_key(id))
            .copied()
            .collect();
        if missing.is_empty() {
            return Task::none();
        }
        run(
            db,
            move |db| db.journal_thumbnails(&missing),
            Message::ThumbnailsLoaded,
        )
    }

    fn plant_name(&self, id: i64) -> Option<&str> {
        self.plants
            .iter()
            .find(|plant| plant.id == id)
            .map(|plant| plant.common_name.as_str())
    }

    fn area_name(&self, id: i64) -> Option<&str> {
        self.homestead
            .areas
            .iter()
            .find(|area| area.id == id)
            .map(|area| area.name.as_str())
    }

    /// What an entry is about: its area and its planting or plant.
    fn subject(&self, entry: &JournalEntry) -> Vec<String> {
        let mut subject = Vec::new();
        if let Some(area) = entry.area_id.and_then(|id| self.area_name(id)) {
            subject.push(area.to_string());
        }
        match entry
            .planting_id
            .and_then(|id| self.homestead.plantings.iter().find(|p| p.id == id))
        {
            Some(planting) => subject.push(planting_label(planting, &self.plants)),
            None => {
                if let Some(plant) = entry.plant_id.and_then(|id| self.plant_name(id)) {
                    subject.push(plant.to_string());
                }
            }
        }
        subject
    }

    fn open_editor(&mut self, entry: &JournalEntry) -> (Task<Message>, Output) {
        let choices = self
            .homestead
            .plantings
            .iter()
            .filter(|p| p.status.is_current() || Some(p.id) == entry.planting_id)
            .map(|p| PlantingChoice {
                id: p.id,
                area_id: p.area_id,
                plant_id: p.plant_id,
                label: planting_label(p, &self.plants),
            })
            .collect();
        self.editor = Some(JournalEditor::new(
            entry,
            &self.homestead.areas,
            choices,
            &self.thumbnails,
        ));

        // Swap the thumbnails for full-size photos as they load.
        let loads = match &self.db {
            Some(db) => entry
                .photos
                .iter()
                .map(|&id| {
                    run(
                        db.clone(),
                        move |db| db.journal_photo(id),
                        move |result| Message::PhotoLoaded(id, result),
                    )
                })
                .collect(),
            None => Vec::new(),
        };
        (Task::batch(loads), Output::ShowDrawer)
    }

    /// Opens the editor on a new entry for today, about a planting if one is given.
    fn new_entry(&mut self, planting_id: Option<i64>) -> (Task<Message>, Output) {
        let mut entry = JournalEntry::new(jiff::ZonedDateTime::now().date());
        if let Some(planting) =
            planting_id.and_then(|id| self.homestead.plantings.iter().find(|p| p.id == id))
        {
            entry.area_id = Some(planting.area_id);
            entry.planting_id = Some(planting.id);
            entry.plant_id = Some(planting.plant_id);
        }
        self.open_editor(&entry)
    }

    pub fn update(&mut self, message: Message) -> (Task<Message>, Output) {
        let task = match message {
            Message::Loaded(Ok((entries, plants, homestead))) => {
                self.entries = entries;
                self.plants = plants;
                self.homestead = homestead;
                self.status = Status::Ready;
                let thumbnails = self.load_thumbnails();
                if let Some(planting_id) = self.new_entry_for.take() {
                    let (open, output) = self.new_entry(Some(planting_id));
                    return (Task::batch([thumbnails, open]), output);
                }
                thumbnails
            }
            Message::Loaded(Err(why)) => {
                match self.status {
                    Status::Loading => self.status = Status::Failed(why),
                    _ => self.error = Some(fl!("journal-save-error", error = why)),
                }
                Task::none()
            }
            Message::ThumbnailsLoaded(Ok(thumbnails)) => {
                for (id, data) in thumbnails {
                    self.thumbnails.insert(id, Handle::from_bytes(data));
                }
                Task::none()
            }
            Message::ThumbnailsLoaded(Err(why)) | Message::PhotoLoaded(_, Err(why)) => {
                self.error = Some(fl!("journal-load-error", error = why));
                Task::none()
            }
            Message::PhotoLoaded(id, Ok(Some(data))) => {
                if let Some(editor) = &mut self.editor {
                    editor.update(journal_editor::Message::PhotoLoaded(id, data));
                }
                Task::none()
            }
            Message::PhotoLoaded(_, Ok(None)) => Task::none(),
            Message::Search(query) => {
                self.query = query;
                Task::none()
            }
            Message::Kind(index) => {
                self.kind = index;
                Task::none()
            }
            Message::PreviousYear => {
                self.year -= 1;
                Task::none()
            }
            Message::NextYear => {
                self.year += 1;
                Task::none()
            }
            Message::NewEntry => return self.new_entry(None),
            Message::NewEntryFor(planting_id) => {
                self.new_entry_for = Some(planting_id);
                self.reload()
            }
            Message::Open(id) => {
                let Some(entry) = self.entries.iter().find(|e| e.id == id).cloned() else {
                    return (Task::none(), Output::None);
                };
                return self.open_editor(&entry);
            }
            Message::ConfirmDelete => {
                let Some(id) = self.confirm_delete.take() else {
                    return (Task::none(), Output::None);
                };
                self.editor = None;
                return (
                    self.change(move |db| db.delete_journal_entry(id)),
                    Output::CloseDrawer,
                );
            }
            Message::CancelDelete => {
                self.confirm_delete = None;
                Task::none()
            }
            Message::Editor(message) => return self.update_editor(message),
        };
        (task, Output::None)
    }

    fn update_editor(&mut self, message: journal_editor::Message) -> (Task<Message>, Output) {
        let Some(editor) = &mut self.editor else {
            return (Task::none(), Output::None);
        };
        match editor.update(message) {
            journal_editor::Output::None => (Task::none(), Output::None),
            journal_editor::Output::ChoosePhotos => (choose_photos(), Output::None),
            journal_editor::Output::Save(entry, photos) => {
                self.editor = None;
                let change =
                    self.change(move |db| db.save_journal_entry(&entry, &photos).map(|_| ()));
                (change, Output::CloseDrawer)
            }
            journal_editor::Output::Cancel => {
                self.editor = None;
                (Task::none(), Output::CloseDrawer)
            }
            journal_editor::Output::Delete(id) => {
                self.confirm_delete = Some(id);
                (Task::none(), Output::None)
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let content: Element<_> = match &self.status {
            Status::Loading => widget::text::body(fl!("journal-loading")).into(),
            Status::Failed(why) => {
                widget::text::body(fl!("journal-load-error", error = why.as_str())).into()
            }
            Status::Ready => cosmic::iced::widget::responsive(move |size| {
                // The entries take three fifths of the room, but no more than reads
                // comfortably; the harvest totals get the rest.
                let gap = f32::from(spacing.space_l);
                let entries_width = ((size.width - gap) * 0.6).min(MAX_ENTRIES_WIDTH);
                let entries: Element<_> = widget::scrollable(self.entries_view())
                    .width(Length::Fixed(entries_width))
                    .height(Length::Fill)
                    .into();
                let harvests: Element<_> = widget::scrollable(self.harvests_view())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into();
                widget::row::with_capacity(2)
                    .push(entries)
                    .push(harvests)
                    .spacing(spacing.space_l)
                    .height(Length::Fill)
                    .into()
            })
            .into(),
        };

        let toolbar = widget::row::with_capacity(3)
            .push(
                widget::search_input(fl!("journal-search"), &self.query)
                    .on_input(Message::Search)
                    .on_clear(Message::Search(String::new()))
                    .width(Length::Fill),
            )
            .push(widget::dropdown(
                &self.kind_options,
                Some(self.kind),
                Message::Kind,
            ))
            .push(
                widget::button::standard(fl!("journal-new"))
                    .leading_icon(icon::from_name("list-add-symbolic"))
                    .on_press_maybe(self.db.is_some().then_some(Message::NewEntry)),
            )
            .spacing(spacing.space_s)
            .align_y(Alignment::Center);

        let mut page = widget::column::with_capacity(3)
            .push(toolbar)
            .spacing(spacing.space_s)
            .height(Length::Fill);
        if let Some(why) = &self.error {
            page = page.push(widget::text::body(why.as_str()));
        }
        page.push(content).into()
    }

    fn entries_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        if self.entries.is_empty() {
            return widget::text::body(fl!("journal-empty")).into();
        }

        let kind = self
            .kind
            .checked_sub(1)
            .and_then(|i| EntryKind::ALL.get(i).copied());
        let query = self.query.trim();
        let entries = self.entries.iter().filter(|entry| {
            kind.is_none_or(|kind| entry.kind == kind)
                && (query.is_empty()
                    || entry.matches(query)
                    || self
                        .subject(entry)
                        .iter()
                        .any(|s| s.to_lowercase().contains(&query.to_lowercase())))
        });

        // Group by month, newest first.
        let mut column = widget::column::with_capacity(16).spacing(spacing.space_s);
        let mut month = None;
        let mut list: Option<widget::ListColumn<'_, Message>> = None;
        for entry in entries {
            let this_month = (entry.date.year(), entry.date.month());
            if month != Some(this_month) {
                if let Some(list) = list.take() {
                    column = column.push(list);
                }
                column = column.push(widget::text::heading(month_title(entry.date)));
                month = Some(this_month);
            }
            list = Some(list.unwrap_or_default().add(self.entry_row(entry)));
        }
        match list {
            Some(list) => column.push(list).into(),
            None => widget::text::body(fl!("journal-no-matches")).into(),
        }
    }

    fn entry_row<'a>(&'a self, entry: &'a JournalEntry) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();

        let mut column = widget::column::with_capacity(4)
            .spacing(spacing.space_xxs)
            .push(widget::text::heading(entry_title(entry, true)));
        let subject = self.subject(entry);
        if !subject.is_empty() {
            column = column.push(widget::text::caption(subject.join(" · ")));
        }
        if !entry.text.is_empty() {
            column = column.push(widget::text::body(preview(&entry.text, PREVIEW_CHARS)));
        }
        if !entry.photos.is_empty() {
            let mut thumbs = widget::row::with_capacity(MAX_THUMBNAILS + 1)
                .spacing(spacing.space_xxs)
                .align_y(Alignment::Center);
            for id in entry.photos.iter().take(MAX_THUMBNAILS) {
                if let Some(handle) = self.thumbnails.get(id) {
                    thumbs = thumbs.push(
                        widget::image(handle.clone())
                            .width(Length::Fixed(96.0))
                            .height(Length::Fixed(72.0))
                            .content_fit(ContentFit::Cover),
                    );
                }
            }
            if entry.photos.len() > MAX_THUMBNAILS {
                thumbs = thumbs.push(widget::text::caption(fl!(
                    "journal-photo-count",
                    count = entry.photos.len()
                )));
            }
            column = column.push(thumbs);
        }

        widget::button::custom(column.width(Length::Fill))
            .class(cosmic::theme::Button::Text)
            .on_press(Message::Open(entry.id))
            .width(Length::Fill)
            .into()
    }

    fn harvests_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let header = widget::row::with_capacity(3)
            .push(tooltip(
                widget::button::icon(icon::from_name("go-previous-symbolic"))
                    .on_press(Message::PreviousYear),
                widget::text::body(fl!("journal-previous-year")),
                tooltip::Position::Bottom,
            ))
            .push(
                widget::text::title4(fl!("journal-harvests", year = self.year.to_string()))
                    .width(Length::Fill),
            )
            .push(tooltip(
                widget::button::icon(icon::from_name("go-next-symbolic"))
                    .on_press(Message::NextYear),
                widget::text::body(fl!("journal-next-year")),
                tooltip::Position::Bottom,
            ))
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        let totals = journal::harvest_totals(&self.entries, self.year);
        let body: Element<_> = if totals.is_empty() {
            widget::text::body(fl!("journal-harvests-empty", year = self.year.to_string())).into()
        } else {
            totals
                .iter()
                .fold(widget::list_column(), |list, total| {
                    list.add(self.total_row(total))
                })
                .into()
        };

        widget::column::with_capacity(2)
            .push(header)
            .push(body)
            .spacing(spacing.space_s)
            .into()
    }

    fn total_row(&self, total: &HarvestTotal) -> Element<'_, Message> {
        let name = total
            .plant_id
            .and_then(|id| self.plant_name(id))
            .map_or_else(|| fl!("journal-unlinked"), str::to_string);
        widget::row::with_capacity(2)
            .push(
                widget::column::with_capacity(2)
                    .push(widget::text::body(name))
                    .push(widget::text::caption(fl!(
                        "journal-harvest-count",
                        count = total.harvests
                    )))
                    .width(Length::Fill),
            )
            .push(widget::text::heading(fl!(
                "journal-amount-unit",
                amount = format_amount(total.amount),
                unit = total.unit.label()
            )))
            .align_y(Alignment::Center)
            .into()
    }

    /// The title of the entry drawer.
    pub fn drawer_title(&self) -> String {
        match &self.editor {
            Some(editor) if editor.is_new() => fl!("journal-new-title"),
            _ => fl!("journal-edit-title"),
        }
    }

    /// The content of the entry drawer.
    pub fn drawer_view(&self) -> Element<'_, Message> {
        match &self.editor {
            Some(editor) => editor.view().map(Message::Editor),
            None => widget::text::body("").into(),
        }
    }

    /// Buttons at the bottom of the entry drawer.
    pub fn drawer_footer(&self) -> Option<Element<'_, Message>> {
        self.editor
            .as_ref()
            .map(|editor| editor.footer().map(Message::Editor))
    }

    /// Called when the user closes the drawer without saving.
    pub fn close_drawer(&mut self) {
        self.editor = None;
        self.confirm_delete = None;
    }

    /// The delete confirmation, while one is open.
    pub fn dialog(&self) -> Option<Element<'_, Message>> {
        self.confirm_delete?;
        Some(
            widget::dialog()
                .title(fl!("journal-delete-title"))
                .body(fl!("journal-delete-body"))
                .primary_action(
                    widget::button::destructive(fl!("journal-delete"))
                        .on_press(Message::ConfirmDelete),
                )
                .secondary_action(
                    widget::button::standard(fl!("cancel")).on_press(Message::CancelDelete),
                )
                .into(),
        )
    }
}

/// How much of an entry's text a summary row shows.
const SUMMARY_CHARS: usize = 100;

/// An entry's heading: optionally its date, then its kind and any harvested amount.
pub fn entry_title(entry: &JournalEntry, with_date: bool) -> String {
    let mut title = Vec::with_capacity(3);
    if with_date {
        title.push(long_date(entry.date));
    }
    title.push(entry.kind.label());
    if let Some((amount, unit)) = entry.harvest() {
        title.push(fl!(
            "journal-amount-unit",
            amount = format_amount(amount),
            unit = unit.label()
        ));
    }
    title.join(" · ")
}

/// A compact, clickable row summarising an entry, for other pages.
pub fn entry_summary<'a, M: Clone + 'a>(
    entry: &JournalEntry,
    with_date: bool,
    on_press: M,
) -> Element<'a, M> {
    let mut column = widget::column::with_capacity(2)
        .push(widget::text::body(entry_title(entry, with_date)))
        .width(Length::Fill);
    if !entry.text.is_empty() {
        column = column.push(widget::text::caption(preview(&entry.text, SUMMARY_CHARS)));
    } else if !entry.photos.is_empty() {
        column = column.push(widget::text::caption(fl!(
            "journal-photo-count",
            count = entry.photos.len()
        )));
    }
    widget::button::custom(column)
        .class(cosmic::theme::Button::Text)
        .on_press(on_press)
        .width(Length::Fill)
        .into()
}

/// The start of a text, at most `max` characters, cut at a character boundary.
pub fn preview(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_string(),
    }
}

/// Asks for photos and prepares them for storage.
fn choose_photos() -> Task<Message> {
    Task::perform(
        async {
            let dialog = file_chooser::open::Dialog::new()
                .title(fl!("journal-photos-choose"))
                .filter(
                    file_chooser::FileFilter::new(&fl!("editor-image-filter")).mimetype("image/*"),
                );
            let paths = match dialog.open_files().await {
                Ok(response) => response
                    .urls()
                    .iter()
                    .map(|url| {
                        url.to_file_path()
                            .map_err(|()| fl!("editor-image-not-local"))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                Err(file_chooser::Error::Cancelled) => return Ok(Vec::new()),
                Err(why) => return Err(why.to_string()),
            };
            tokio::task::spawn_blocking(move || {
                paths
                    .iter()
                    .map(|path| {
                        let data = photo::load(path)?;
                        let thumbnail = photo::thumbnail(&data)?;
                        Ok(NewPhoto { data, thumbnail })
                    })
                    .collect::<Result<Vec<_>, String>>()
            })
            .await
            .map_err(|why| why.to_string())?
        },
        |result| Message::Editor(journal_editor::Message::PhotosChosen(result)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_for_a_planting_wait_for_fresh_data() {
        use crate::homestead::{Area, Planting};

        let mut page = JournalPage::default();
        let (_, output) = page.update(Message::NewEntryFor(20));
        assert_eq!(output, Output::None);
        assert!(page.editor.is_none(), "waits for the reload");

        let area = Area {
            id: 2,
            ..Area::new("Orchard".into())
        };
        let planting = Planting {
            id: 20,
            ..Planting::new(2, 200)
        };
        let homestead = Homestead {
            areas: vec![area],
            plantings: vec![planting],
            ..Homestead::default()
        };
        let (_, output) = page.update(Message::Loaded(Ok((Vec::new(), Vec::new(), homestead))));
        assert_eq!(output, Output::ShowDrawer);
        let editor = page.editor.as_ref().expect("editor opened");
        assert!(editor.is_new());
        assert_eq!(editor.link(), (Some(2), Some(20), Some(200)));

        // Only once.
        let (_, output) = page.update(Message::Loaded(Ok(Default::default())));
        assert_eq!(output, Output::None);
    }

    #[test]
    fn previews_cut_long_text() {
        assert_eq!(preview("short", PREVIEW_CHARS), "short");
        let long = "é".repeat(PREVIEW_CHARS + 10);
        let cut = preview(&long, PREVIEW_CHARS);
        assert!(cut.ends_with('…'));
        assert_eq!(cut.chars().count(), PREVIEW_CHARS + 1);
    }
}
