// SPDX-License-Identifier: MPL-2.0

//! The plant database page: search, filter and browse plants.

use crate::fl;
use crate::plant::{Function, Layer, Plant, Sun, Water};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::widget;

/// Messages emitted by the plants page.
#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Result<Vec<Plant>, String>),
    Search(String),
    FilterLayer(usize),
    FilterFunction(usize),
    Select(i64),
}

/// What the app should do in response to a page message.
pub enum Action {
    None,
    ShowDetail,
}

enum Status {
    Loading,
    Ready,
    Failed(String),
}

pub struct PlantsPage {
    status: Status,
    plants: Vec<Plant>,
    query: String,
    /// Selected dropdown indices; 0 means "any".
    layer_filter: usize,
    function_filter: usize,
    layer_options: Vec<String>,
    function_options: Vec<String>,
    selected: Option<i64>,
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
            status: Status::Loading,
            plants: Vec::new(),
            query: String::new(),
            layer_filter: 0,
            function_filter: 0,
            layer_options,
            function_options,
            selected: None,
        }
    }
}

impl PlantsPage {
    pub fn update(&mut self, message: Message) -> Action {
        match message {
            Message::Loaded(Ok(plants)) => {
                self.plants = plants;
                self.status = Status::Ready;
            }
            Message::Loaded(Err(why)) => {
                self.status = Status::Failed(why);
            }
            Message::Search(query) => self.query = query,
            Message::FilterLayer(index) => self.layer_filter = index,
            Message::FilterFunction(index) => self.function_filter = index,
            Message::Select(id) => {
                self.selected = Some(id);
                return Action::ShowDetail;
            }
        }
        Action::None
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

        widget::column::with_capacity(3)
            .push(widget::text::title3(fl!("plants")))
            .push(filters)
            .push(body)
            .spacing(spacing.space_s)
            .height(Length::Fill)
            .into()
    }

    /// The detail view for the selected plant, shown in the context drawer.
    pub fn detail_view(&self) -> Element<'_, Message> {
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

        let mut content = widget::column::with_capacity(5)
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
