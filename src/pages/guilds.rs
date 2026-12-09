// SPDX-License-Identifier: MPL-2.0

//! The guilds page: build plant guilds and see which roles they fill.

use crate::db::{self, Database};
use crate::fl;
use crate::guild::{self, Analysis, Guild, Zones};
use crate::plant::{Layer, Plant};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, icon, text_editor, tooltip};
use std::collections::{BTreeSet, HashMap};

/// The most plant search results shown when adding a plant.
const MAX_SEARCH_RESULTS: usize = 8;

#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<(Vec<Plant>, Vec<Guild>), String>),
    Open(i64),
    Back,
    New,
    Created(Result<i64, String>),
    Name(String),
    Notes(text_editor::Action),
    PlantQuery(String),
    AddPlant(i64),
    RemovePlant(i64),
    Quantity(i64, u32),
    ToggleCentral(i64),
    /// Show a plant's details on the plants page. Handled by the app.
    ShowPlant(i64),
    Saved(Result<(), String>),
    RequestDelete,
    CancelDelete,
    ConfirmDelete,
    Deleted(Result<(), String>),
}

enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct GuildsPage {
    db: Option<Database>,
    status: Status,
    /// Every plant, including hidden ones that may still be guild members.
    plants: Vec<Plant>,
    guilds: Vec<Guild>,
    /// The guild being viewed; `None` shows the list of guilds.
    open: Option<i64>,
    notes: text_editor::Content,
    plant_query: String,
    /// A save is in flight; further changes wait in `pending`.
    saving: bool,
    pending: BTreeSet<i64>,
    confirm_delete: bool,
    error: Option<String>,
}

impl Default for GuildsPage {
    fn default() -> Self {
        Self {
            db: None,
            status: Status::Loading,
            plants: Vec::new(),
            guilds: Vec::new(),
            open: None,
            notes: text_editor::Content::new(),
            plant_query: String::new(),
            saving: false,
            pending: BTreeSet::new(),
            confirm_delete: false,
            error: None,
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

impl GuildsPage {
    /// Starts using the opened database and loads guilds from it.
    pub fn set_database(&mut self, db: Database) -> Task<Message> {
        self.db = Some(db);
        self.reload()
    }

    /// Shows that the database couldn't be opened.
    pub fn set_database_error(&mut self, why: String) {
        self.status = Status::Failed(why);
    }

    /// Reloads plants and guilds, e.g. after plants were edited elsewhere.
    pub fn reload(&self) -> Task<Message> {
        match &self.db {
            Some(db) => run(
                db,
                |db| Ok((db.all_plants()?, db.guilds()?)),
                Message::Loaded,
            ),
            None => Task::none(),
        }
    }

    fn guild(&self) -> Option<&Guild> {
        let id = self.open?;
        self.guilds.iter().find(|guild| guild.id == id)
    }

    fn guild_mut(&mut self) -> Option<&mut Guild> {
        let id = self.open?;
        self.guilds.iter_mut().find(|guild| guild.id == id)
    }

    fn plant(&self, id: i64) -> Option<&Plant> {
        self.plants.iter().find(|plant| plant.id == id)
    }

    /// Applies a change to the open guild and saves it.
    fn edit(&mut self, change: impl FnOnce(&mut Guild)) -> Task<Message> {
        let Some(guild) = self.guild_mut() else {
            return Task::none();
        };
        change(guild);
        let id = guild.id;
        self.save(id)
    }

    /// Saves a guild. Saves run one at a time so they reach the database in order; a
    /// guild changed while a save is in flight is saved again afterwards.
    fn save(&mut self, id: i64) -> Task<Message> {
        if self.saving {
            self.pending.insert(id);
            return Task::none();
        }
        let (Some(db), Some(guild)) = (&self.db, self.guilds.iter().find(|g| g.id == id)) else {
            return Task::none();
        };
        self.saving = true;
        let guild = guild.clone();
        run(db, move |db| db.save_guild(&guild), Message::Saved)
    }

    fn open_guild(&mut self, id: i64) {
        self.open = Some(id);
        self.plant_query.clear();
        let notes = self.guild().map_or("", |guild| guild.notes.as_str());
        self.notes = text_editor::Content::with_text(notes);
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded(Ok((plants, guilds))) => {
                self.plants = plants;
                // Keep local edits to guilds that haven't reached the database yet.
                let unsaved: HashMap<i64, Guild> = self
                    .guilds
                    .drain(..)
                    .filter(|guild| self.pending.contains(&guild.id) || self.saving)
                    .map(|guild| (guild.id, guild))
                    .collect();
                self.guilds = guilds
                    .into_iter()
                    .map(|guild| unsaved.get(&guild.id).cloned().unwrap_or(guild))
                    .collect();
                // Drop members whose plants were deleted.
                for guild in &mut self.guilds {
                    guild
                        .members
                        .retain(|m| self.plants.iter().any(|p| p.id == m.plant_id));
                }
                if self.open.is_some() && self.guild().is_none() {
                    self.open = None;
                }
                self.status = Status::Ready;
            }
            Message::Loaded(Err(why)) => self.status = Status::Failed(why),
            Message::Open(id) => self.open_guild(id),
            Message::Back => {
                self.open = None;
                self.confirm_delete = false;
            }
            Message::New => {
                if let Some(db) = &self.db {
                    let name = fl!("guild-new-name");
                    return run(db, move |db| db.insert_guild(&name), Message::Created);
                }
            }
            Message::Created(Ok(id)) => {
                self.guilds.push(Guild {
                    id,
                    name: fl!("guild-new-name"),
                    notes: String::new(),
                    members: Vec::new(),
                });
                self.open_guild(id);
            }
            Message::Created(Err(why)) | Message::Deleted(Err(why)) => {
                self.error = Some(fl!("guilds-save-error", error = why));
            }
            Message::Name(name) => return self.edit(|guild| guild.name = name),
            Message::Notes(action) => {
                let is_edit = action.is_edit();
                self.notes.perform(action);
                if is_edit {
                    let notes = self.notes.text().trim_end().to_string();
                    return self.edit(|guild| guild.notes = notes);
                }
            }
            Message::PlantQuery(query) => self.plant_query = query,
            Message::AddPlant(id) => {
                self.plant_query.clear();
                return self.edit(|guild| guild.add(id));
            }
            Message::RemovePlant(id) => return self.edit(|guild| guild.remove(id)),
            Message::Quantity(id, quantity) => {
                return self.edit(|guild| guild.set_quantity(id, quantity));
            }
            Message::ToggleCentral(id) => return self.edit(|guild| guild.toggle_central(id)),
            Message::Saved(result) => {
                self.saving = false;
                match result {
                    Ok(()) => self.error = None,
                    Err(why) => self.error = Some(fl!("guilds-save-error", error = why)),
                }
                if let Some(next) = self.pending.pop_first() {
                    return self.save(next);
                }
            }
            Message::RequestDelete => self.confirm_delete = true,
            Message::CancelDelete => self.confirm_delete = false,
            Message::ConfirmDelete => {
                self.confirm_delete = false;
                if let (Some(db), Some(id)) = (&self.db, self.open.take()) {
                    self.guilds.retain(|guild| guild.id != id);
                    self.pending.remove(&id);
                    return run(db, move |db| db.delete_guild(id), Message::Deleted);
                }
            }
            Message::Deleted(Ok(())) | Message::ShowPlant(_) => {}
        }
        Task::none()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let content = match (&self.status, self.guild()) {
            (Status::Loading, _) => widget::text::body(fl!("guilds-loading")).into(),
            (Status::Failed(why), _) => {
                widget::text::body(fl!("guilds-load-error", error = why.as_str())).into()
            }
            (Status::Ready, Some(guild)) => self.guild_view(guild),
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
            .push(widget::text::title3(fl!("guilds")).width(Length::Fill))
            .push(
                widget::button::standard(fl!("guild-new"))
                    .leading_icon(icon::from_name("list-add-symbolic"))
                    .on_press_maybe(self.db.is_some().then_some(Message::New)),
            )
            .align_y(Alignment::Center);

        let body: Element<_> = if self.guilds.is_empty() {
            widget::text::body(fl!("guilds-empty")).into()
        } else {
            let list = self
                .guilds
                .iter()
                .fold(widget::list_column(), |list, guild| {
                    let central = guild
                        .central()
                        .and_then(|id| self.plant(id))
                        .map(|plant| plant.common_name.as_str());
                    let count = guild.members.len();
                    let summary = match central {
                        Some(name) => fl!("guild-summary-central", name = name, count = count),
                        None => fl!("guild-summary", count = count),
                    };
                    list.add(
                        widget::list::button(
                            widget::column::with_capacity(2)
                                .push(widget::text::body(display_name(guild)))
                                .push(widget::text::caption(summary)),
                        )
                        .on_press(Message::Open(guild.id)),
                    )
                });
            widget::scrollable(list).height(Length::Fill).into()
        };

        widget::column::with_capacity(2)
            .push(header)
            .push(body)
            .spacing(spacing.space_s)
            .height(Length::Fill)
            .into()
    }

    fn guild_view<'a>(&'a self, guild: &'a Guild) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();
        let analysis = guild::analyse(guild, &self.plants);

        let header = widget::row::with_capacity(3)
            .push(
                widget::button::icon(icon::from_name("go-previous-symbolic"))
                    .on_press(Message::Back),
            )
            .push(
                widget::text_input(fl!("guild-name"), &guild.name)
                    .on_input(Message::Name)
                    .width(Length::Fill),
            )
            .push(widget::button::destructive(fl!("guild-delete")).on_press(Message::RequestDelete))
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        let left = widget::column::with_capacity(4)
            .spacing(spacing.space_s)
            .push(widget::text::heading(fl!("guild-plants")))
            .push(self.members_view(guild))
            .push(self.picker_view(guild))
            .push(widget::text::heading(fl!("section-notes")))
            .push(
                text_editor::text_editor(&self.notes)
                    .placeholder(fl!("guild-notes-placeholder"))
                    .on_action(Message::Notes)
                    .height(Length::Fixed(160.0)),
            )
            .width(Length::FillPortion(3));

        let right = self.analysis_view(&analysis);

        let body = widget::row::with_capacity(2)
            .push(left)
            .push(right)
            .spacing(spacing.space_l);

        widget::column::with_capacity(2)
            .push(header)
            .push(widget::scrollable(body).height(Length::Fill))
            .spacing(spacing.space_m)
            .height(Length::Fill)
            .into()
    }

    fn members_view<'a>(&'a self, guild: &'a Guild) -> Element<'a, Message> {
        if guild.members.is_empty() {
            return widget::text::body(fl!("guild-no-plants")).into();
        }

        let spacing = cosmic::theme::spacing();
        guild
            .members
            .iter()
            .filter_map(|member| Some((member, self.plant(member.plant_id)?)))
            .fold(widget::list_column(), |list, (member, plant)| {
                let id = plant.id;
                let (star, star_tip) = if member.central {
                    ("starred-symbolic", fl!("guild-central"))
                } else {
                    ("non-starred-symbolic", fl!("guild-make-central"))
                };

                let mut details = plant.layer.label();
                if let Some((min, max)) = plant.zones {
                    details = fl!(
                        "guild-member-details",
                        layer = details,
                        zones = fl!("value-zones-short", min = min, max = max)
                    );
                }
                if plant.hidden {
                    details = fl!("guild-member-hidden", details = details);
                }

                let row = widget::row::with_capacity(4)
                    .push(tooltip(
                        widget::button::icon(icon::from_name(star))
                            .on_press(Message::ToggleCentral(id)),
                        widget::text::body(star_tip),
                        tooltip::Position::Top,
                    ))
                    .push(
                        widget::column::with_capacity(2)
                            .push(plant_name(plant))
                            .push(widget::text::caption(details))
                            .width(Length::Fill),
                    )
                    .push(widget::spin_button(
                        member.quantity.to_string(),
                        fl!("guild-quantity"),
                        member.quantity,
                        1,
                        1,
                        999,
                        move |quantity| Message::Quantity(id, quantity),
                    ))
                    .push(tooltip(
                        widget::button::icon(icon::from_name("edit-delete-symbolic"))
                            .on_press(Message::RemovePlant(id)),
                        widget::text::body(fl!("guild-remove-plant")),
                        tooltip::Position::Top,
                    ))
                    .spacing(spacing.space_xs)
                    .align_y(Alignment::Center);
                list.add(row)
            })
            .into()
    }

    /// Search box and results for adding a plant.
    fn picker_view<'a>(&'a self, guild: &'a Guild) -> Element<'a, Message> {
        let search = widget::search_input(fl!("guild-add-plant"), &self.plant_query)
            .on_input(Message::PlantQuery)
            .on_clear(Message::PlantQuery(String::new()));

        if self.plant_query.trim().is_empty() {
            return search.into();
        }

        let matches = self
            .plants
            .iter()
            .filter(|plant| !plant.hidden && !guild.contains(plant.id))
            .filter(|plant| plant.matches(&self.plant_query))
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
                            .spacing(cosmic::theme::spacing().space_xs)
                            .align_y(Alignment::Center),
                    )
                    .on_press(Message::AddPlant(plant.id)),
                )
            });

        widget::column::with_capacity(2)
            .push(search)
            .push(matches)
            .spacing(cosmic::theme::spacing().space_xs)
            .into()
    }

    fn analysis_view(&self, analysis: &Analysis) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let names = |ids: &[i64]| {
            ids.iter()
                .filter_map(|&id| self.plant(id))
                .map(|plant| plant.common_name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };

        // Roles
        let roles = analysis.roles.iter().fold(
            widget::column::with_capacity(analysis.roles.len()).spacing(spacing.space_s),
            |column, (role, filled_by)| {
                let (status_icon, detail) = if filled_by.is_empty() {
                    ("dialog-warning-symbolic", fl!("guild-role-missing"))
                } else {
                    ("object-select-symbolic", names(filled_by))
                };

                let mut entry = widget::column::with_capacity(3)
                    .push(widget::text::body(role.label()))
                    .push(widget::text::caption(detail))
                    .spacing(spacing.space_xxxs);

                if let Some(suggestions) = analysis.suggestions.get(role)
                    && !suggestions.is_empty()
                {
                    let buttons = suggestions
                        .iter()
                        .filter_map(|&id| self.plant(id))
                        .map(|plant| {
                            widget::button::text(plant.common_name.as_str())
                                .leading_icon(icon::from_name("list-add-symbolic"))
                                .on_press(Message::AddPlant(plant.id))
                                .into()
                        })
                        .collect();
                    entry = entry.push(
                        widget::flex_row(buttons)
                            .row_spacing(spacing.space_xxxs)
                            .column_spacing(spacing.space_xxs),
                    );
                }

                column.push(
                    widget::row::with_capacity(2)
                        .push(icon::from_name(status_icon).size(16).icon())
                        .push(entry.width(Length::Fill))
                        .spacing(spacing.space_xs),
                )
            },
        );

        // Layers
        let (filled, empty): (Vec<_>, Vec<_>) = analysis
            .layers
            .iter()
            .partition(|(_, plants)| !plants.is_empty());
        let mut layers = filled.iter().fold(
            widget::column::with_capacity(filled.len() + 1).spacing(spacing.space_xxs),
            |column, (layer, ids)| {
                column.push(widget::text::body(fl!(
                    "guild-layer-filled",
                    layer = layer.label(),
                    plants = names(ids)
                )))
            },
        );
        if !empty.is_empty() {
            let empty = empty
                .iter()
                .map(|(layer, _): &&(Layer, Vec<i64>)| layer.label())
                .collect::<Vec<_>>()
                .join(", ");
            layers = layers.push(widget::text::caption(fl!(
                "guild-layers-empty",
                layers = empty
            )));
        }

        // Hardiness
        let zones = match analysis.zones {
            Zones::Unknown => fl!("guild-zones-unknown"),
            Zones::Shared(min, max) => fl!("guild-zones-shared", min = min, max = max),
            Zones::Conflict => fl!("guild-zones-conflict"),
        };

        widget::column::with_capacity(6)
            .spacing(spacing.space_s)
            .push(widget::text::heading(fl!("guild-roles")))
            .push(roles)
            .push(widget::text::heading(fl!("guild-layers")))
            .push(layers)
            .push(widget::text::heading(fl!("field-zones")))
            .push(widget::text::body(zones))
            .width(Length::FillPortion(2))
            .into()
    }

    /// The delete confirmation dialog, while one is pending.
    pub fn dialog(&self) -> Option<Element<'_, Message>> {
        if !self.confirm_delete {
            return None;
        }
        let guild = self.guild()?;
        Some(
            widget::dialog()
                .title(fl!("guild-delete-title", name = display_name(guild)))
                .body(fl!("guild-delete-body"))
                .primary_action(
                    widget::button::destructive(fl!("guild-delete"))
                        .on_press(Message::ConfirmDelete),
                )
                .secondary_action(
                    widget::button::standard(fl!("cancel")).on_press(Message::CancelDelete),
                )
                .into(),
        )
    }
}

/// A plant's name, linking to its details unless it is hidden.
fn plant_name(plant: &Plant) -> Element<'_, Message> {
    if plant.hidden {
        widget::text::body(plant.common_name.as_str()).into()
    } else {
        widget::button::link(plant.common_name.clone())
            .padding(0)
            .on_press(Message::ShowPlant(plant.id))
            .into()
    }
}

fn display_name(guild: &Guild) -> String {
    if guild.name.trim().is_empty() {
        fl!("guild-untitled")
    } else {
        guild.name.clone()
    }
}
