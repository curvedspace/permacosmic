// SPDX-License-Identifier: MPL-2.0

//! The plant database page: search, filter, browse and edit plants.

use super::plant_editor::{self, ImageChange, PlantEditor};
use crate::db::{self, Database};
use crate::fl;
use crate::photo;
use crate::plant::{Function, Layer, Plant, Sun, Water};
use cosmic::dialog::file_chooser;
use cosmic::iced::{Alignment, ContentFit, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, image::Handle};
use std::collections::HashMap;

/// Messages emitted by the plants page.
#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<Vec<Plant>, String>),
    Search(String),
    FilterLayer(usize),
    FilterFunction(usize),
    Select(i64),
    ImageLoaded(i64, Result<Option<Vec<u8>>, String>),
    Add,
    Edit,
    Editor(plant_editor::Message),
    Saved(Result<i64, String>),
    RequestDelete(i64),
    CancelDelete,
    ConfirmDelete,
    Deleted(Result<(), String>),
    RestoreHidden,
    Restored(Result<usize, String>),
}

/// What the app should do with the context drawer after a page message.
pub enum Output {
    None,
    ShowDrawer,
    CloseDrawer,
    /// Plants were added, changed or removed.
    PlantsChanged,
}

enum Status {
    Loading,
    Ready,
    Failed(String),
}

/// What the context drawer shows.
enum Drawer {
    Detail,
    Editor(Box<PlantEditor>),
}

pub struct PlantsPage {
    db: Option<Database>,
    status: Status,
    plants: Vec<Plant>,
    /// Decoded images by plant id.
    images: HashMap<i64, Handle>,
    query: String,
    /// Selected dropdown indices; 0 means "any".
    layer_filter: usize,
    function_filter: usize,
    layer_options: Vec<String>,
    function_options: Vec<String>,
    selected: Option<i64>,
    drawer: Drawer,
    /// The plant awaiting delete confirmation.
    confirm_delete: Option<i64>,
    /// An error from the last action, shown above the list.
    error: Option<String>,
}

impl Default for PlantsPage {
    fn default() -> Self {
        let layer_options = std::iter::once(fl!("filter-any-layer"))
            .chain(Layer::ALL.iter().map(|layer| layer.label()))
            .collect();
        let function_options = std::iter::once(fl!("filter-any-function"))
            .chain(Function::ALL.iter().map(|function| function.label()))
            .collect();

        Self {
            db: None,
            status: Status::Loading,
            plants: Vec::new(),
            images: HashMap::new(),
            query: String::new(),
            layer_filter: 0,
            function_filter: 0,
            layer_options,
            function_options,
            selected: None,
            drawer: Drawer::Detail,
            confirm_delete: None,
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

impl PlantsPage {
    /// Starts using the opened database and loads the plants from it.
    pub fn set_database(&mut self, db: Database) -> Task<Message> {
        self.db = Some(db);
        self.reload()
    }

    /// Shows that the database couldn't be opened.
    pub fn set_database_error(&mut self, why: String) {
        self.status = Status::Failed(why);
    }

    fn reload(&self) -> Task<Message> {
        match &self.db {
            Some(db) => run(db, Database::plants, Message::Loaded),
            None => Task::none(),
        }
    }

    /// Loads the selected plant's image if it has one that isn't cached yet.
    fn load_selected_image(&self) -> Task<Message> {
        let (Some(db), Some(plant)) = (&self.db, self.selected()) else {
            return Task::none();
        };
        if !plant.has_image || self.images.contains_key(&plant.id) {
            return Task::none();
        }
        let id = plant.id;
        run(
            db,
            move |db| db.plant_image(id),
            move |result| Message::ImageLoaded(id, result),
        )
    }

    #[allow(
        clippy::too_many_lines,
        reason = "a flat match over the page's messages"
    )]
    pub fn update(&mut self, message: Message) -> (Task<Message>, Output) {
        let task = match message {
            Message::Loaded(Ok(plants)) => {
                self.plants = plants;
                self.status = Status::Ready;
                self.load_selected_image()
            }
            Message::Loaded(Err(why)) => {
                self.status = Status::Failed(why);
                Task::none()
            }
            Message::Search(query) => {
                self.query = query;
                Task::none()
            }
            Message::FilterLayer(index) => {
                self.layer_filter = index;
                Task::none()
            }
            Message::FilterFunction(index) => {
                self.function_filter = index;
                Task::none()
            }
            Message::Select(id) => {
                self.selected = Some(id);
                self.drawer = Drawer::Detail;
                return (self.load_selected_image(), Output::ShowDrawer);
            }
            Message::ImageLoaded(id, Ok(Some(bytes))) => {
                let handle = Handle::from_bytes(bytes);
                if let Drawer::Editor(editor) = &mut self.drawer
                    && editor.id() == Some(id)
                {
                    editor.set_stored_image(handle.clone());
                }
                self.images.insert(id, handle);
                Task::none()
            }
            Message::ImageLoaded(_, Ok(None)) => Task::none(),
            Message::ImageLoaded(_, Err(why)) => {
                self.error = Some(fl!("plants-image-load-error", error = why));
                Task::none()
            }
            Message::Add => {
                self.drawer = Drawer::Editor(Box::new(PlantEditor::new()));
                return (Task::none(), Output::ShowDrawer);
            }
            Message::Edit => {
                if let Some(plant) = self.selected() {
                    let image = self.images.get(&plant.id).cloned();
                    self.drawer = Drawer::Editor(Box::new(PlantEditor::edit(plant, image)));
                }
                return (Task::none(), Output::ShowDrawer);
            }
            Message::Editor(message) => return self.update_editor(message),
            Message::Saved(Ok(id)) => {
                self.selected = Some(id);
                self.drawer = Drawer::Detail;
                return (self.reload(), Output::PlantsChanged);
            }
            Message::Saved(Err(why)) => {
                if let Drawer::Editor(editor) = &mut self.drawer {
                    editor.set_error(fl!("plants-save-error", error = why));
                }
                Task::none()
            }
            Message::RequestDelete(id) => {
                self.confirm_delete = Some(id);
                Task::none()
            }
            Message::CancelDelete => {
                self.confirm_delete = None;
                Task::none()
            }
            Message::ConfirmDelete => {
                let (Some(db), Some(id)) = (&self.db, self.confirm_delete.take()) else {
                    return (Task::none(), Output::None);
                };
                self.images.remove(&id);
                if self.selected == Some(id) {
                    self.selected = None;
                }
                self.drawer = Drawer::Detail;
                let task = run(db, move |db| db.delete_plant(id), Message::Deleted);
                return (task, Output::CloseDrawer);
            }
            Message::Deleted(result) => {
                if let Err(why) = result {
                    self.error = Some(fl!("plants-delete-error", error = why));
                }
                return (self.reload(), Output::PlantsChanged);
            }
            Message::RestoreHidden => match &self.db {
                Some(db) => run(db, Database::restore_hidden_plants, Message::Restored),
                None => Task::none(),
            },
            Message::Restored(result) => {
                if let Err(why) = result {
                    self.error = Some(fl!("plants-restore-error", error = why));
                }
                return (self.reload(), Output::PlantsChanged);
            }
        };
        (task, Output::None)
    }

    fn update_editor(&mut self, message: plant_editor::Message) -> (Task<Message>, Output) {
        let Drawer::Editor(editor) = &mut self.drawer else {
            return (Task::none(), Output::None);
        };

        let task = match editor.update(message) {
            plant_editor::Output::None => Task::none(),
            plant_editor::Output::ChooseImage => choose_image(),
            plant_editor::Output::Save(plant, image) => {
                let Some(db) = &self.db else {
                    return (Task::none(), Output::None);
                };
                if !matches!(image, ImageChange::Keep) {
                    self.images.remove(&plant.id);
                }
                run(db, move |db| save(db, &plant, image), Message::Saved)
            }
            plant_editor::Output::Cancel => {
                let output = if editor.is_new() {
                    Output::CloseDrawer
                } else {
                    Output::None
                };
                self.drawer = Drawer::Detail;
                return (Task::none(), output);
            }
            plant_editor::Output::Delete(id) => {
                self.confirm_delete = Some(id);
                Task::none()
            }
        };
        (task, Output::None)
    }

    /// The plant currently shown in the detail drawer.
    pub fn selected(&self) -> Option<&Plant> {
        let id = self.selected?;
        self.plants.iter().find(|plant| plant.id == id)
    }

    fn filtered(&self) -> impl Iterator<Item = &Plant> {
        let layer = self
            .layer_filter
            .checked_sub(1)
            .and_then(|i| Layer::ALL.get(i));
        let function = self
            .function_filter
            .checked_sub(1)
            .and_then(|i| Function::ALL.get(i));

        self.plants.iter().filter(move |plant| {
            layer.is_none_or(|layer| plant.layer == *layer)
                && function.is_none_or(|function| plant.functions.contains(function))
                && plant.matches(&self.query)
        })
    }

    pub fn view(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();

        let body: Element<_> = match &self.status {
            Status::Loading => widget::text::body(fl!("plants-loading")).into(),
            Status::Failed(why) => {
                widget::text::body(fl!("plants-load-error", error = why.as_str())).into()
            }
            Status::Ready => {
                let mut count = 0;
                let list = self.filtered().fold(widget::list_column(), |list, plant| {
                    count += 1;
                    list.add(
                        widget::list::button(plant_row(plant))
                            .selected(self.selected == Some(plant.id))
                            .on_press(Message::Select(plant.id)),
                    )
                });

                if count == 0 {
                    widget::text::body(fl!("plants-none-found")).into()
                } else {
                    widget::column::with_capacity(2)
                        .push(widget::text::caption(fl!("plants-count", count = count)))
                        .push(widget::scrollable(list).height(Length::Fill))
                        .spacing(spacing.space_xs)
                        .into()
                }
            }
        };

        let header = widget::row::with_capacity(2)
            .push(widget::text::title3(fl!("plants")).width(Length::Fill))
            .push(
                widget::button::standard(fl!("plant-add"))
                    .leading_icon(widget::icon::from_name("list-add-symbolic"))
                    .on_press_maybe(self.db.is_some().then_some(Message::Add)),
            )
            .align_y(Alignment::Center);

        let filters = widget::row::with_capacity(3)
            .push(
                widget::search_input(fl!("plants-search"), &self.query)
                    .on_input(Message::Search)
                    .on_clear(Message::Search(String::new()))
                    .width(Length::Fill),
            )
            .push(widget::dropdown(
                &self.layer_options,
                Some(self.layer_filter),
                Message::FilterLayer,
            ))
            .push(widget::dropdown(
                &self.function_options,
                Some(self.function_filter),
                Message::FilterFunction,
            ))
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        let mut page = widget::column::with_capacity(4)
            .push(header)
            .push(filters)
            .spacing(spacing.space_s)
            .height(Length::Fill);
        if let Some(why) = &self.error {
            page = page.push(widget::text::body(why.as_str()));
        }
        page.push(body).into()
    }

    /// The title of the context drawer.
    pub fn drawer_title(&self) -> String {
        match &self.drawer {
            Drawer::Editor(editor) if editor.is_new() => fl!("plant-add"),
            Drawer::Editor(_) => fl!("plant-edit-title"),
            Drawer::Detail => self
                .selected()
                .map_or_else(String::new, |plant| plant.common_name.clone()),
        }
    }

    /// The content of the context drawer.
    pub fn drawer_view(&self) -> Element<'_, Message> {
        match &self.drawer {
            Drawer::Editor(editor) => editor.view().map(Message::Editor),
            Drawer::Detail => self.detail_view(),
        }
    }

    /// Buttons at the bottom of the context drawer.
    pub fn drawer_footer(&self) -> Option<Element<'_, Message>> {
        match &self.drawer {
            Drawer::Editor(editor) => Some(editor.footer().map(Message::Editor)),
            Drawer::Detail => {
                let plant = self.selected()?;
                Some(
                    widget::row::with_capacity(3)
                        .push(
                            widget::button::destructive(fl!("plant-delete"))
                                .on_press(Message::RequestDelete(plant.id)),
                        )
                        .push(widget::space::horizontal())
                        .push(widget::button::standard(fl!("plant-edit")).on_press(Message::Edit))
                        .spacing(cosmic::theme::spacing().space_xs)
                        .into(),
                )
            }
        }
    }

    /// The delete confirmation dialog, while one is pending.
    pub fn dialog(&self) -> Option<Element<'_, Message>> {
        let id = self.confirm_delete?;
        let plant = self.plants.iter().find(|plant| plant.id == id)?;
        let body = if plant.builtin {
            fl!("plant-delete-builtin-body")
        } else {
            fl!("plant-delete-body")
        };

        Some(
            widget::dialog()
                .title(fl!("plant-delete-title", name = plant.common_name.as_str()))
                .body(body)
                .primary_action(
                    widget::button::destructive(fl!("plant-delete"))
                        .on_press(Message::ConfirmDelete),
                )
                .secondary_action(
                    widget::button::standard(fl!("cancel")).on_press(Message::CancelDelete),
                )
                .into(),
        )
    }

    fn detail_view(&self) -> Element<'_, Message> {
        let Some(plant) = self.selected() else {
            return widget::text::body(fl!("plants-none-selected")).into();
        };
        let spacing = cosmic::theme::spacing();
        let unknown = || fl!("value-unknown");

        let zones = plant.zones.map_or_else(unknown, |(min, max)| {
            fl!("value-zones", min = min, max = max)
        });
        let size = |metres: Option<f32>| {
            metres.map_or_else(unknown, |m| fl!("value-metres", metres = format!("{m}")))
        };
        let sun = join(plant.sun.iter().map(|sun: &Sun| sun.label())).unwrap_or_else(unknown);
        let water = plant.water.map_or_else(unknown, Water::label);

        let growing = widget::settings::section()
            .title(fl!("section-growing"))
            .add(widget::settings::item(
                fl!("field-layer"),
                widget::text::body(plant.layer.label()),
            ))
            .add(widget::settings::item(
                fl!("field-lifecycle"),
                widget::text::body(plant.lifecycle.label()),
            ))
            .add(widget::settings::item(
                fl!("field-zones"),
                widget::text::body(zones),
            ))
            .add(widget::settings::item(
                fl!("field-height"),
                widget::text::body(size(plant.height_m)),
            ))
            .add(widget::settings::item(
                fl!("field-spread"),
                widget::text::body(size(plant.spread_m)),
            ))
            .add(widget::settings::item(
                fl!("field-sun"),
                widget::text::body(sun),
            ))
            .add(widget::settings::item(
                fl!("field-water"),
                widget::text::body(water),
            ));

        let none = || fl!("value-none");
        let functions = join(plant.functions.iter().map(|f| f.label())).unwrap_or_else(none);
        let edible = join(plant.edible_parts.iter().map(|p| p.label())).unwrap_or_else(none);

        let uses = widget::settings::section()
            .title(fl!("section-uses"))
            .add(widget::settings::item_row(vec![
                widget::column::with_capacity(2)
                    .push(widget::text::heading(fl!("field-functions")))
                    .push(widget::text::body(functions))
                    .into(),
            ]))
            .add(widget::settings::item_row(vec![
                widget::column::with_capacity(2)
                    .push(widget::text::heading(fl!("field-edible-parts")))
                    .push(widget::text::body(edible))
                    .into(),
            ]));

        let mut content = widget::column::with_capacity(6);
        if let Some(handle) = self.images.get(&plant.id) {
            content = content.push(
                widget::image(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fill)
                    .height(Length::Fixed(240.0)),
            );
        }
        let mut content = content
            .push(widget::text::body(plant.scientific_name.as_str()))
            .push(widget::text::caption(plant.family.as_str()))
            .push(growing)
            .push(uses)
            .spacing(spacing.space_s);

        if !plant.notes.is_empty() {
            content = content.push(widget::settings::section().title(fl!("section-notes")).add(
                widget::settings::item_row(vec![widget::text::body(plant.notes.as_str()).into()]),
            ));
        }

        content.into()
    }
}

/// Inserts or updates a plant and applies the image change, returning the plant's id.
fn save(db: &Database, plant: &Plant, image: ImageChange) -> db::Result<i64> {
    let id = if plant.id == 0 {
        db.insert_plant(plant)?
    } else {
        db.update_plant(plant)?;
        plant.id
    };
    match image {
        ImageChange::Keep => {}
        ImageChange::Replace(jpeg) => db.set_plant_image(id, Some(&jpeg))?,
        ImageChange::Remove => db.set_plant_image(id, None)?,
    }
    Ok(id)
}

/// Asks the user for an image file through the desktop portal and prepares it for
/// storage.
fn choose_image() -> Task<Message> {
    Task::perform(
        async {
            let dialog = file_chooser::open::Dialog::new()
                .title(fl!("editor-image-choose"))
                .filter(
                    file_chooser::FileFilter::new(&fl!("editor-image-filter")).mimetype("image/*"),
                );
            let path = match dialog.open_file().await {
                Ok(response) => response
                    .url()
                    .to_file_path()
                    .map_err(|()| fl!("editor-image-not-local"))?,
                Err(file_chooser::Error::Cancelled) => return Ok(None),
                Err(why) => return Err(why.to_string()),
            };
            match tokio::task::spawn_blocking(move || photo::load(&path)).await {
                Ok(result) => result.map(Some),
                Err(why) => Err(why.to_string()),
            }
        },
        |result| Message::Editor(plant_editor::Message::ImageChosen(result)),
    )
}

/// A row in the plant list.
fn plant_row(plant: &Plant) -> Element<'_, Message> {
    let names = widget::column::with_capacity(2)
        .push(widget::text::body(plant.common_name.as_str()))
        .push(widget::text::caption(plant.scientific_name.as_str()))
        .width(Length::Fill);

    let zones = plant.zones.map_or_else(String::new, |(min, max)| {
        fl!("value-zones-short", min = min, max = max)
    });

    widget::row::with_capacity(3)
        .push(names)
        .push(widget::text::caption(plant.layer.label()))
        .push(widget::text::caption(zones).width(Length::Fixed(72.0)))
        .spacing(cosmic::theme::spacing().space_s)
        .align_y(Alignment::Center)
        .into()
}

/// Joins labels with commas, or `None` if there are none.
fn join(labels: impl Iterator<Item = String>) -> Option<String> {
    let joined = labels.collect::<Vec<_>>().join(", ");
    (!joined.is_empty()).then_some(joined)
}
