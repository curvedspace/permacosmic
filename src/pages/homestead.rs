// SPDX-License-Identifier: MPL-2.0

//! The homestead page: growing areas and what is planted in them.

use super::journal::entry_summary;
use super::planting_editor::{self, PlantingEditor};
use crate::db::{self, Database};
use crate::fl;
use crate::guild::Guild;
use crate::homestead::{
    self, Area, AreaKind, Homestead, MAX_PERMACULTURE_ZONE, Planting, outside_zone,
};
use crate::journal::{self as garden_journal, JournalEntry, format_amount};
use crate::plant::{Plant, Sun};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, icon, text_editor, tooltip};
use std::collections::{BTreeSet, HashMap};

/// The most journal entries a planting's drawer lists.
const MAX_JOURNAL_ENTRIES: usize = 8;

type Loaded = (Vec<Plant>, Vec<Guild>, Homestead, Vec<JournalEntry>);

/// The most plant search results shown when adding a plant.
const MAX_SEARCH_RESULTS: usize = 8;

/// The highest USDA hardiness zone offered.
const MAX_HARDINESS_ZONE: u8 = 13;

#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<Loaded, String>),
    HomesteadLoaded(Result<Homestead, String>),
    SiteZone(usize),
    SiteZoneSaved(Result<(), String>),
    Open(i64),
    Back,
    NewArea,
    AreaCreated(Result<i64, String>),
    Name(String),
    Kind(usize),
    PermacultureZone(usize),
    Size(String),
    Sun(usize),
    Notes(text_editor::Action),
    AreaSaved(Result<(), String>),
    RequestDeleteArea,
    CancelDeleteArea,
    ConfirmDeleteArea,
    PlantQuery(String),
    AddPlant(i64),
    AddGuild(usize),
    PlantingsAdded(Result<(Vec<i64>, Homestead), String>),
    ShowPast(bool),
    EditPlanting(i64),
    Editor(planting_editor::Message),
    /// Opens a journal entry on the journal page; handled by the app.
    ShowJournalEntry(i64),
    /// Starts a journal entry about a planting; handled by the app.
    AddJournalEntry(i64),
}

pub use super::DrawerOutput as Output;

enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct HomesteadPage {
    db: Option<Database>,
    status: Status,
    /// Every plant, including hidden ones that may still be planted.
    plants: Vec<Plant>,
    guilds: Vec<Guild>,
    homestead: Homestead,
    journal: Vec<JournalEntry>,
    /// The area being viewed; `None` shows the list of areas.
    open: Option<i64>,
    /// Text of the open area's size field, which may not parse yet.
    size: String,
    notes: text_editor::Content,
    plant_query: String,
    show_past: bool,
    /// An area save is in flight; areas changed meanwhile wait in `pending`.
    saving: bool,
    pending: BTreeSet<i64>,
    editor: Option<PlantingEditor>,
    confirm_delete: bool,
    error: Option<String>,
    // Dropdown labels.
    site_zone_options: Vec<String>,
    kind_options: Vec<String>,
    perm_zone_options: Vec<String>,
    sun_options: Vec<String>,
}

impl Default for HomesteadPage {
    fn default() -> Self {
        let unset = || fl!("value-none");
        Self {
            db: None,
            status: Status::Loading,
            plants: Vec::new(),
            guilds: Vec::new(),
            homestead: Homestead::default(),
            journal: Vec::new(),
            open: None,
            size: String::new(),
            notes: text_editor::Content::new(),
            plant_query: String::new(),
            show_past: false,
            saving: false,
            pending: BTreeSet::new(),
            editor: None,
            confirm_delete: false,
            error: None,
            site_zone_options: std::iter::once(fl!("homestead-no-zone"))
                .chain((1..=MAX_HARDINESS_ZONE).map(|zone| zone.to_string()))
                .collect(),
            kind_options: AreaKind::ALL.iter().map(|kind| kind.label()).collect(),
            perm_zone_options: std::iter::once(unset())
                .chain((0..=MAX_PERMACULTURE_ZONE).map(homestead::permaculture_zone_label))
                .collect(),
            sun_options: std::iter::once(fl!("value-unknown"))
                .chain(Sun::ALL.iter().map(|sun| sun.label()))
                .collect(),
        }
    }
}

/// Runs a database call on a blocking thread and maps its result to a message.
fn run<T: Send + 'static>(
    db: &Database,
    call: impl FnOnce(&Database) -> db::Result<T> + Send + 'static,
    done: impl FnOnce(Result<T, String>) -> Message + Send + 'static,
) -> Task<Message> {
    let db = db.clone();
    Task::perform(
        async move {
            match tokio::task::spawn_blocking(move || call(&db)).await {
                Ok(result) => result.map_err(|why| why.to_string()),
                Err(why) => Err(why.to_string()),
            }
        },
        done,
    )
}

impl HomesteadPage {
    /// Starts using the opened database and loads the homestead from it.
    pub fn set_database(&mut self, db: Database) -> Task<Message> {
        self.db = Some(db);
        self.reload()
    }

    /// Shows that the database couldn't be opened.
    pub fn set_database_error(&mut self, why: String) {
        self.status = Status::Failed(why);
    }

    /// Reloads plants, guilds and the homestead, e.g. after they changed elsewhere.
    pub fn reload(&self) -> Task<Message> {
        match &self.db {
            Some(db) => run(
                db,
                |db| {
                    Ok((
                        db.all_plants()?,
                        db.guilds()?,
                        db.homestead()?,
                        db.journal()?,
                    ))
                },
                Message::Loaded,
            ),
            None => Task::none(),
        }
    }

    /// Runs a change to plantings, then reloads the homestead.
    fn change_plantings(
        &self,
        change: impl FnOnce(&Database) -> db::Result<()> + Send + 'static,
    ) -> Task<Message> {
        match &self.db {
            Some(db) => run(
                db,
                |db| {
                    change(db)?;
                    db.homestead()
                },
                Message::HomesteadLoaded,
            ),
            None => Task::none(),
        }
    }

    fn area(&self) -> Option<&Area> {
        let id = self.open?;
        self.homestead.areas.iter().find(|area| area.id == id)
    }

    fn plant(&self, id: i64) -> Option<&Plant> {
        self.plants.iter().find(|plant| plant.id == id)
    }

    fn planting(&self, id: i64) -> Option<&Planting> {
        self.homestead.plantings.iter().find(|p| p.id == id)
    }

    /// Replaces the homestead with freshly loaded data, keeping local edits to areas
    /// that haven't been saved yet.
    fn set_homestead(&mut self, mut loaded: Homestead) {
        let unsaved: HashMap<i64, Area> = self
            .homestead
            .areas
            .drain(..)
            .filter(|area| self.saving || self.pending.contains(&area.id))
            .map(|area| (area.id, area))
            .collect();
        for area in &mut loaded.areas {
            if let Some(local) = unsaved.get(&area.id) {
                area.clone_from(local);
            }
        }
        self.homestead = loaded;
        if self.open.is_some() && self.area().is_none() {
            self.open = None;
        }
        self.status = Status::Ready;
    }

    /// Applies a change to the open area and saves it.
    fn edit_area(&mut self, change: impl FnOnce(&mut Area)) -> Task<Message> {
        let Some(id) = self.open else {
            return Task::none();
        };
        let Some(area) = self.homestead.areas.iter_mut().find(|a| a.id == id) else {
            return Task::none();
        };
        change(area);
        self.save_area(id)
    }

    /// Saves an area. Saves run one at a time so they reach the database in order.
    fn save_area(&mut self, id: i64) -> Task<Message> {
        if self.saving {
            self.pending.insert(id);
            return Task::none();
        }
        let (Some(db), Some(area)) = (&self.db, self.homestead.areas.iter().find(|a| a.id == id))
        else {
            return Task::none();
        };
        self.saving = true;
        let area = area.clone();
        run(db, move |db| db.update_area(&area), Message::AreaSaved)
    }

    fn open_area(&mut self, id: i64) {
        self.open = Some(id);
        self.plant_query.clear();
        let (size, notes) = self.area().map_or((None, String::new()), |area| {
            (area.size_m2, area.notes.clone())
        });
        self.size = size.map_or_else(String::new, |size| size.to_string());
        self.notes = text_editor::Content::with_text(&notes);
    }

    #[allow(
        clippy::too_many_lines,
        reason = "a flat match over the page's messages"
    )]
    pub fn update(&mut self, message: Message) -> (Task<Message>, Output) {
        let task = match message {
            Message::Loaded(Ok((plants, guilds, homestead, journal))) => {
                self.plants = plants;
                self.guilds = guilds;
                self.journal = journal;
                self.set_homestead(homestead);
                Task::none()
            }
            Message::Loaded(Err(why)) => {
                self.status = Status::Failed(why);
                Task::none()
            }
            Message::HomesteadLoaded(Ok(homestead)) => {
                self.set_homestead(homestead);
                Task::none()
            }
            Message::SiteZoneSaved(Ok(()))
            | Message::ShowJournalEntry(_)
            | Message::AddJournalEntry(_) => Task::none(),
            Message::HomesteadLoaded(Err(why))
            | Message::SiteZoneSaved(Err(why))
            | Message::AreaCreated(Err(why))
            | Message::PlantingsAdded(Err(why)) => {
                self.error = Some(fl!("homestead-save-error", error = why));
                Task::none()
            }
            Message::SiteZone(index) => {
                let zone = u8::try_from(index).ok().filter(|zone| *zone > 0);
                self.homestead.hardiness_zone = zone;
                match &self.db {
                    Some(db) => run(
                        db,
                        move |db| db.set_hardiness_zone(zone),
                        Message::SiteZoneSaved,
                    ),
                    None => Task::none(),
                }
            }
            Message::Open(id) => {
                self.open_area(id);
                Task::none()
            }
            Message::Back => {
                self.open = None;
                self.confirm_delete = false;
                self.editor = None;
                return (Task::none(), Output::CloseDrawer);
            }
            Message::NewArea => match &self.db {
                Some(db) => {
                    let area = Area::new(fl!("area-new-name"));
                    run(db, move |db| db.insert_area(&area), Message::AreaCreated)
                }
                None => Task::none(),
            },
            Message::AreaCreated(Ok(id)) => {
                let mut area = Area::new(fl!("area-new-name"));
                area.id = id;
                self.homestead.areas.push(area);
                self.open_area(id);
                Task::none()
            }
            Message::Name(name) => self.edit_area(|area| area.name = name),
            Message::Kind(index) => self.edit_area(|area| area.kind = AreaKind::ALL[index]),
            Message::PermacultureZone(index) => self.edit_area(|area| {
                area.permaculture_zone = index.checked_sub(1).and_then(|z| u8::try_from(z).ok());
            }),
            Message::Size(size) => {
                let parsed = parse_size(&size);
                self.size = size;
                if let Ok(size) = parsed {
                    self.error = None;
                    self.edit_area(|area| area.size_m2 = size)
                } else {
                    self.error = Some(fl!("area-error-size"));
                    Task::none()
                }
            }
            Message::Sun(index) => self.edit_area(|area| {
                area.sun = index.checked_sub(1).and_then(|i| Sun::ALL.get(i).copied());
            }),
            Message::Notes(action) => {
                let is_edit = action.is_edit();
                self.notes.perform(action);
                if is_edit {
                    let notes = self.notes.text().trim_end().to_string();
                    self.edit_area(|area| area.notes = notes)
                } else {
                    Task::none()
                }
            }
            Message::AreaSaved(result) => {
                self.saving = false;
                if let Err(why) = result {
                    self.error = Some(fl!("homestead-save-error", error = why));
                }
                match self.pending.pop_first() {
                    Some(next) => self.save_area(next),
                    None => Task::none(),
                }
            }
            Message::RequestDeleteArea => {
                self.confirm_delete = true;
                Task::none()
            }
            Message::CancelDeleteArea => {
                self.confirm_delete = false;
                Task::none()
            }
            Message::ConfirmDeleteArea => {
                self.confirm_delete = false;
                self.editor = None;
                let Some(id) = self.open.take() else {
                    return (Task::none(), Output::None);
                };
                self.homestead.areas.retain(|area| area.id != id);
                self.pending.remove(&id);
                let task = self.change_plantings(move |db| db.delete_area(id));
                return (task, Output::CloseDrawer);
            }
            Message::PlantQuery(query) => {
                self.plant_query = query;
                Task::none()
            }
            Message::AddPlant(plant_id) => {
                self.plant_query.clear();
                let Some(area_id) = self.open else {
                    return (Task::none(), Output::None);
                };
                self.add_plantings(vec![Planting::new(area_id, plant_id)])
            }
            Message::AddGuild(index) => {
                let (Some(area_id), Some(guild)) = (
                    self.open,
                    index.checked_sub(1).and_then(|i| self.guilds.get(i)),
                ) else {
                    return (Task::none(), Output::None);
                };
                let plantings = guild
                    .members
                    .iter()
                    .filter(|member| self.plant(member.plant_id).is_some())
                    .map(|member| Planting {
                        guild_id: Some(guild.id),
                        quantity: member.quantity,
                        ..Planting::new(area_id, member.plant_id)
                    })
                    .collect();
                self.add_plantings(plantings)
            }
            Message::PlantingsAdded(Ok((ids, homestead))) => {
                self.set_homestead(homestead);
                // Open a single new planting so its details can be filled in.
                if let [id] = ids[..] {
                    return self.update(Message::EditPlanting(id));
                }
                Task::none()
            }
            Message::ShowPast(show) => {
                self.show_past = show;
                Task::none()
            }
            Message::EditPlanting(id) => {
                if let Some(planting) = self.planting(id) {
                    self.editor = Some(PlantingEditor::new(planting, &self.homestead.areas));
                    return (Task::none(), Output::ShowDrawer);
                }
                Task::none()
            }
            Message::Editor(message) => return self.update_editor(message),
        };
        (task, Output::None)
    }

    fn add_plantings(&self, plantings: Vec<Planting>) -> Task<Message> {
        match &self.db {
            Some(db) => run(
                db,
                move |db| {
                    let ids = db.insert_plantings(&plantings)?;
                    Ok((ids, db.homestead()?))
                },
                Message::PlantingsAdded,
            ),
            None => Task::none(),
        }
    }

    fn update_editor(&mut self, message: planting_editor::Message) -> (Task<Message>, Output) {
        let Some(editor) = &mut self.editor else {
            return (Task::none(), Output::None);
        };
        match editor.update(message) {
            planting_editor::Output::None => (Task::none(), Output::None),
            planting_editor::Output::Save(planting) => {
                self.editor = None;
                let task = self.change_plantings(move |db| db.update_planting(&planting));
                (task, Output::CloseDrawer)
            }
            planting_editor::Output::Cancel => {
                self.editor = None;
                (Task::none(), Output::CloseDrawer)
            }
            planting_editor::Output::Delete(id) => {
                self.editor = None;
                let task = self.change_plantings(move |db| db.delete_planting(id));
                (task, Output::CloseDrawer)
            }
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let content = match (&self.status, self.area()) {
            (Status::Loading, _) => widget::text::body(fl!("homestead-loading")).into(),
            (Status::Failed(why), _) => {
                widget::text::body(fl!("homestead-load-error", error = why.as_str())).into()
            }
            (Status::Ready, Some(area)) => self.area_view(area),
            (Status::Ready, None) => self.list_view(),
        };

        let mut page = widget::column::with_capacity(2)
            .spacing(cosmic::theme::spacing().space_s)
            .height(Length::Fill);
        if let Some(why) = &self.error {
            page = page.push(widget::text::body(why.as_str()));
        }
        page.push(content).into()
    }

    fn list_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let header = widget::row::with_capacity(2)
            .push(widget::text::title3(fl!("homestead")).width(Length::Fill))
            .push(
                widget::button::standard(fl!("area-new"))
                    .leading_icon(icon::from_name("list-add-symbolic"))
                    .on_press_maybe(self.db.is_some().then_some(Message::NewArea)),
            )
            .align_y(Alignment::Center);

        let site_zone = widget::row::with_capacity(2)
            .push(widget::text::body(fl!("homestead-site-zone")))
            .push(widget::dropdown(
                &self.site_zone_options,
                Some(usize::from(self.homestead.hardiness_zone.unwrap_or(0))),
                Message::SiteZone,
            ))
            .spacing(spacing.space_s)
            .align_y(Alignment::Center);

        let body: Element<_> = if self.homestead.areas.is_empty() {
            widget::text::body(fl!("homestead-empty")).into()
        } else {
            // Areas arrive sorted by permaculture zone; start a new group at each change.
            let mut groups = widget::column::with_capacity(8).spacing(spacing.space_m);
            let mut current: Option<(Option<u8>, widget::ListColumn<'_, Message>)> = None;
            for area in &self.homestead.areas {
                if current
                    .as_ref()
                    .is_some_and(|(zone, _)| *zone != area.permaculture_zone)
                {
                    let (zone, list) = current.take().unwrap();
                    groups = groups.push(group(zone, list));
                }
                let (_, list) =
                    current.get_or_insert_with(|| (area.permaculture_zone, widget::list_column()));
                let count = self
                    .homestead
                    .plantings
                    .iter()
                    .filter(|p| p.area_id == area.id && p.status.is_current())
                    .count();
                let item = widget::list::button(
                    widget::column::with_capacity(2)
                        .push(widget::text::body(area_name(area)))
                        .push(widget::text::caption(fl!(
                            "area-summary",
                            kind = area.kind.label(),
                            count = count
                        ))),
                )
                .on_press(Message::Open(area.id));
                *list = std::mem::take(list).add(item);
            }
            if let Some((zone, list)) = current {
                groups = groups.push(group(zone, list));
            }
            widget::scrollable(groups).height(Length::Fill).into()
        };

        widget::column::with_capacity(3)
            .push(header)
            .push(site_zone)
            .push(body)
            .spacing(spacing.space_s)
            .height(Length::Fill)
            .into()
    }

    fn area_view<'a>(&'a self, area: &'a Area) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();

        let header = widget::row::with_capacity(3)
            .push(
                widget::button::icon(icon::from_name("go-previous-symbolic"))
                    .on_press(Message::Back),
            )
            .push(
                widget::text_input(fl!("area-name"), &area.name)
                    .on_input(Message::Name)
                    .width(Length::Fill),
            )
            .push(
                widget::button::destructive(fl!("area-delete"))
                    .on_press(Message::RequestDeleteArea),
            )
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        let field = |label: String, control: Element<'a, Message>| -> Element<'a, Message> {
            widget::column::with_capacity(2)
                .spacing(spacing.space_xxs)
                .push(widget::text::caption(label))
                .push(control)
                .into()
        };
        let kind_index = AreaKind::ALL.iter().position(|k| *k == area.kind);
        let sun_index = area
            .sun
            .and_then(|sun| Sun::ALL.iter().position(|s| *s == sun))
            .map_or(0, |i| i + 1);
        let details = widget::flex_row(vec![
            field(
                fl!("area-kind"),
                widget::dropdown(&self.kind_options, kind_index, Message::Kind).into(),
            ),
            field(
                fl!("area-permaculture-zone"),
                widget::dropdown(
                    &self.perm_zone_options,
                    Some(area.permaculture_zone.map_or(0, |z| usize::from(z) + 1)),
                    Message::PermacultureZone,
                )
                .into(),
            ),
            field(
                fl!("area-size"),
                widget::text_input("", &self.size)
                    .on_input(Message::Size)
                    .width(Length::Fixed(100.0))
                    .into(),
            ),
            field(
                fl!("area-sun"),
                widget::dropdown(&self.sun_options, Some(sun_index), Message::Sun).into(),
            ),
        ])
        .row_spacing(spacing.space_s)
        .column_spacing(spacing.space_m);

        let body = widget::column::with_capacity(6)
            .spacing(spacing.space_s)
            .push(details)
            .push(
                widget::row::with_capacity(2)
                    .push(widget::text::heading(fl!("area-plantings")).width(Length::Fill))
                    .push(
                        widget::checkbox(self.show_past)
                            .label(fl!("area-show-past"))
                            .on_toggle(Message::ShowPast),
                    )
                    .align_y(Alignment::Center),
            )
            .push(self.plantings_view(area))
            .push(self.adders_view())
            .push(widget::text::heading(fl!("section-notes")))
            .push(
                text_editor::text_editor(&self.notes)
                    .on_action(Message::Notes)
                    .height(Length::Fixed(140.0)),
            );

        widget::column::with_capacity(2)
            .push(header)
            .push(widget::scrollable(body).height(Length::Fill))
            .spacing(spacing.space_m)
            .height(Length::Fill)
            .into()
    }

    fn plantings_view<'a>(&'a self, area: &'a Area) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let site_zone = self.homestead.hardiness_zone;
        let mut plantings: Vec<(&Planting, &Plant)> = self
            .homestead
            .plantings
            .iter()
            .filter(|p| p.area_id == area.id && (self.show_past || p.status.is_current()))
            .filter_map(|p| Some((p, self.plant(p.plant_id)?)))
            .collect();
        plantings.sort_by(|(a, a_plant), (b, b_plant)| {
            b.status
                .is_current()
                .cmp(&a.status.is_current())
                .then_with(|| a_plant.common_name.cmp(&b_plant.common_name))
        });

        if plantings.is_empty() {
            return widget::text::body(fl!("area-no-plantings")).into();
        }

        plantings
            .into_iter()
            .fold(widget::list_column(), |list, (planting, plant)| {
                let mut name = plant.common_name.clone();
                if !planting.variety.is_empty() {
                    name = format!("{name} '{}'", planting.variety);
                }
                let summary = match planting.planted_on {
                    Some(date) => fl!(
                        "planting-summary-dated",
                        status = planting.status.label(),
                        quantity = planting.quantity,
                        date = date.to_string()
                    ),
                    None => fl!(
                        "planting-summary",
                        status = planting.status.label(),
                        quantity = planting.quantity
                    ),
                };

                let mut row = widget::row::with_capacity(2)
                    .push(
                        widget::column::with_capacity(2)
                            .push(widget::text::body(name))
                            .push(widget::text::caption(summary))
                            .width(Length::Fill),
                    )
                    .spacing(spacing.space_xs)
                    .align_y(Alignment::Center);
                if let Some((min, max)) = plant.zones
                    && outside_zone(plant, site_zone)
                {
                    row = row.push(tooltip(
                        icon::from_name("dialog-warning-symbolic").size(16).icon(),
                        widget::text::body(fl!("planting-outside-zone", min = min, max = max)),
                        tooltip::Position::Left,
                    ));
                }

                list.add(widget::list::button(row).on_press(Message::EditPlanting(planting.id)))
            })
            .into()
    }

    /// Controls for adding a plant or a whole guild to the open area.
    fn adders_view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let mut guild_options = vec![fl!("area-add-guild")];
        guild_options.extend(self.guilds.iter().map(|guild| guild.name.clone()));

        let search = widget::row::with_capacity(2)
            .push(
                widget::search_input(fl!("area-add-plant"), &self.plant_query)
                    .on_input(Message::PlantQuery)
                    .on_clear(Message::PlantQuery(String::new()))
                    .width(Length::Fill),
            )
            .push(widget::dropdown(guild_options, Some(0), Message::AddGuild))
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        if self.plant_query.trim().is_empty() {
            return search.into();
        }

        let matches = self
            .plants
            .iter()
            .filter(|plant| !plant.hidden && plant.matches(&self.plant_query))
            .take(MAX_SEARCH_RESULTS)
            .fold(widget::list_column(), |list, plant| {
                list.add(
                    widget::list::button(
                        widget::row::with_capacity(2)
                            .push(icon::from_name("list-add-symbolic").size(16).icon())
                            .push(
                                widget::column::with_capacity(2)
                                    .push(widget::text::body(plant.common_name.as_str()))
                                    .push(widget::text::caption(plant.scientific_name.as_str())),
                            )
                            .spacing(spacing.space_xs)
                            .align_y(Alignment::Center),
                    )
                    .on_press(Message::AddPlant(plant.id)),
                )
            });

        widget::column::with_capacity(2)
            .push(search)
            .push(matches)
            .spacing(spacing.space_xs)
            .into()
    }

    /// The title of the planting drawer.
    pub fn drawer_title(&self) -> String {
        self.editor
            .as_ref()
            .and_then(|editor| self.plant(editor.plant_id()))
            .map_or_else(|| fl!("planting-edit-title"), |p| p.common_name.clone())
    }

    /// The content of the planting drawer.
    pub fn drawer_view(&self) -> Element<'_, Message> {
        let Some(editor) = &self.editor else {
            return widget::text::body("").into();
        };
        let spacing = cosmic::theme::spacing();

        let mut header = widget::column::with_capacity(3).spacing(spacing.space_xxs);
        if let Some(plant) = self.plant(editor.plant_id()) {
            header = header.push(widget::text::body(plant.scientific_name.as_str()));
            if let Some((min, max)) = plant.zones
                && outside_zone(plant, self.homestead.hardiness_zone)
            {
                header = header.push(
                    widget::text::body(fl!("planting-outside-zone", min = min, max = max))
                        .class(cosmic::theme::Text::Accent),
                );
            }
        }
        if let Some(guild) = editor
            .guild_id()
            .and_then(|id| self.guilds.iter().find(|g| g.id == id))
        {
            header = header.push(widget::text::caption(fl!(
                "planting-from-guild",
                guild = guild.name.as_str()
            )));
        }

        widget::column::with_capacity(2)
            .push(editor.view(header.into()).map(Message::Editor))
            .push(self.planting_journal(editor.planting_id()))
            .spacing(spacing.space_l)
            .into()
    }

    /// A planting's journal entries and what it has yielded.
    fn planting_journal(&self, planting_id: i64) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let entries: Vec<&JournalEntry> = self
            .journal
            .iter()
            .filter(|entry| entry.planting_id == Some(planting_id))
            .collect();

        let mut column = widget::column::with_capacity(5)
            .spacing(spacing.space_s)
            .push(widget::text::heading(fl!("journal")));

        let totals = garden_journal::total_harvest(entries.iter().copied());
        if !totals.is_empty() {
            let amounts: Vec<String> = totals
                .iter()
                .map(|(unit, amount)| {
                    fl!(
                        "journal-amount-unit",
                        amount = format_amount(*amount),
                        unit = unit.label()
                    )
                })
                .collect();
            column = column.push(widget::text::body(fl!(
                "planting-journal-total",
                amounts = amounts.join(", ")
            )));
        }

        if entries.is_empty() {
            column = column.push(widget::text::caption(fl!("planting-journal-empty")));
        } else {
            column = column.push(entries.iter().take(MAX_JOURNAL_ENTRIES).fold(
                widget::list_column(),
                |list, entry| {
                    list.add(entry_summary(
                        entry,
                        true,
                        Message::ShowJournalEntry(entry.id),
                    ))
                },
            ));
            let more = entries.len().saturating_sub(MAX_JOURNAL_ENTRIES);
            if more > 0 {
                column = column.push(widget::text::caption(fl!(
                    "planting-journal-more",
                    count = more
                )));
            }
        }

        column
            .push(
                widget::button::standard(fl!("planting-journal-add"))
                    .leading_icon(icon::from_name("list-add-symbolic"))
                    .on_press(Message::AddJournalEntry(planting_id)),
            )
            .into()
    }

    /// Buttons at the bottom of the planting drawer.
    pub fn drawer_footer(&self) -> Option<Element<'_, Message>> {
        self.editor
            .as_ref()
            .map(|_| PlantingEditor::footer().map(Message::Editor))
    }

    /// Called when the user closes the drawer without saving.
    pub fn close_drawer(&mut self) {
        self.editor = None;
    }

    /// The delete confirmation dialog, while one is pending.
    pub fn dialog(&self) -> Option<Element<'_, Message>> {
        if !self.confirm_delete {
            return None;
        }
        let area = self.area()?;
        Some(
            widget::dialog()
                .title(fl!("area-delete-title", name = area_name(area)))
                .body(fl!("area-delete-body"))
                .primary_action(
                    widget::button::destructive(fl!("area-delete"))
                        .on_press(Message::ConfirmDeleteArea),
                )
                .secondary_action(
                    widget::button::standard(fl!("cancel")).on_press(Message::CancelDeleteArea),
                )
                .into(),
        )
    }
}

/// A heading for a permaculture zone, followed by its areas.
fn group(zone: Option<u8>, list: widget::ListColumn<'_, Message>) -> Element<'_, Message> {
    let title = zone.map_or_else(|| fl!("value-none"), homestead::permaculture_zone_label);
    widget::column::with_capacity(2)
        .push(widget::text::heading(title))
        .push(list)
        .spacing(cosmic::theme::spacing().space_xs)
        .into()
}

fn area_name(area: &Area) -> String {
    if area.name.trim().is_empty() {
        fl!("area-untitled")
    } else {
        area.name.clone()
    }
}

/// Parses an optional area in square metres: `Ok(None)` when blank, `Err` when
/// invalid.
fn parse_size(value: &str) -> Result<Option<f32>, ()> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    match value.replace(',', ".").parse::<f32>() {
        Ok(size) if size.is_finite() && size >= 0.0 => Ok(Some(size)),
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_optional_but_must_be_valid() {
        assert_eq!(parse_size(""), Ok(None));
        assert_eq!(parse_size("12,5"), Ok(Some(12.5)));
        assert_eq!(parse_size("-3"), Err(()));
        assert_eq!(parse_size("big"), Err(()));
    }
}
