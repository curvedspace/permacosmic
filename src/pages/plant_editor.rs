// SPDX-License-Identifier: MPL-2.0

//! The form for adding or editing a plant, shown in the context drawer.

use crate::fl;
use crate::plant::{EdiblePart, Function, Layer, Lifecycle, Plant, Sun, Water};
use cosmic::iced::{Alignment, ContentFit, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, image::Handle, text_editor};
use std::collections::BTreeSet;

/// The highest USDA hardiness zone offered in the zone dropdowns.
const MAX_ZONE: u8 = 13;

#[derive(Clone, Debug)]
pub enum Message {
    CommonName(String),
    ScientificName(String),
    Family(String),
    Layer(usize),
    Lifecycle(usize),
    ZoneMin(usize),
    ZoneMax(usize),
    Height(String),
    Spread(String),
    Sun(Sun, bool),
    Water(usize),
    Function(Function, bool),
    EdiblePart(EdiblePart, bool),
    Notes(text_editor::Action),
    ChooseImage,
    /// A processed JPEG, `Ok(None)` if the user cancelled, or an error.
    ImageChosen(Result<Option<Vec<u8>>, String>),
    RemoveImage,
    Save,
    Cancel,
    Delete,
}

/// What should happen to the plant's stored image when saving.
#[derive(Clone, Debug, Default)]
pub enum ImageChange {
    #[default]
    Keep,
    Replace(Vec<u8>),
    Remove,
}

/// What the plants page should do in response to an editor message.
pub enum Output {
    None,
    ChooseImage,
    Save(Box<Plant>, ImageChange),
    Cancel,
    Delete(i64),
}

pub struct PlantEditor {
    /// The plant being edited; `None` when adding a new plant.
    id: Option<i64>,
    builtin: bool,
    common_name: String,
    scientific_name: String,
    family: String,
    layer: usize,
    lifecycle: usize,
    /// Dropdown indices; 0 means no zone given.
    zone_min: usize,
    zone_max: usize,
    height: String,
    spread: String,
    sun: BTreeSet<Sun>,
    /// Dropdown index; 0 means unknown.
    water: usize,
    functions: BTreeSet<Function>,
    edible_parts: BTreeSet<EdiblePart>,
    notes: text_editor::Content,
    image: ImageChange,
    preview: Option<Handle>,
    choosing_image: bool,
    error: Option<String>,
    layer_options: Vec<String>,
    lifecycle_options: Vec<String>,
    zone_options: Vec<String>,
    water_options: Vec<String>,
}

impl PlantEditor {
    /// A form for a new plant.
    pub fn new() -> Self {
        Self::edit(&Plant::new(), None).with_id(None)
    }

    /// A form pre-filled from an existing plant and its image, if loaded.
    pub fn edit(plant: &Plant, image: Option<Handle>) -> Self {
        let zone_index = |zone: u8| usize::from(zone.min(MAX_ZONE));
        let format_metres =
            |metres: Option<f32>| metres.map_or_else(String::new, |m| m.to_string());

        Self {
            id: Some(plant.id),
            builtin: plant.builtin,
            common_name: plant.common_name.clone(),
            scientific_name: plant.scientific_name.clone(),
            family: plant.family.clone(),
            layer: index_of(Layer::ALL, plant.layer),
            lifecycle: index_of(Lifecycle::ALL, plant.lifecycle),
            zone_min: plant.zones.map_or(0, |(min, _)| zone_index(min)),
            zone_max: plant.zones.map_or(0, |(_, max)| zone_index(max)),
            height: format_metres(plant.height_m),
            spread: format_metres(plant.spread_m),
            sun: plant.sun.iter().copied().collect(),
            water: plant
                .water
                .map_or(0, |water| index_of(Water::ALL, water) + 1),
            functions: plant.functions.iter().copied().collect(),
            edible_parts: plant.edible_parts.iter().copied().collect(),
            notes: text_editor::Content::with_text(&plant.notes),
            image: ImageChange::Keep,
            preview: image,
            choosing_image: false,
            error: None,
            layer_options: Layer::ALL.iter().map(|layer| layer.label()).collect(),
            lifecycle_options: Lifecycle::ALL.iter().map(|lc| lc.label()).collect(),
            zone_options: std::iter::once(fl!("value-none"))
                .chain((1..=MAX_ZONE).map(|zone| zone.to_string()))
                .collect(),
            water_options: std::iter::once(fl!("value-unknown"))
                .chain(Water::ALL.iter().map(|water| water.label()))
                .collect(),
        }
    }

    fn with_id(mut self, id: Option<i64>) -> Self {
        self.id = id;
        self
    }

    /// The id of the plant being edited, if it already exists.
    pub fn id(&self) -> Option<i64> {
        self.id
    }

    /// Whether the form is for a new plant.
    pub fn is_new(&self) -> bool {
        self.id.is_none()
    }

    /// Shows the plant's stored image once it has loaded, unless the user has already
    /// chosen a different one.
    pub fn set_stored_image(&mut self, handle: Handle) {
        if matches!(self.image, ImageChange::Keep) {
            self.preview = Some(handle);
        }
    }

    pub fn update(&mut self, message: Message) -> Output {
        match message {
            Message::CommonName(value) => self.common_name = value,
            Message::ScientificName(value) => self.scientific_name = value,
            Message::Family(value) => self.family = value,
            Message::Layer(index) => self.layer = index,
            Message::Lifecycle(index) => self.lifecycle = index,
            Message::ZoneMin(index) => self.zone_min = index,
            Message::ZoneMax(index) => self.zone_max = index,
            Message::Height(value) => self.height = value,
            Message::Spread(value) => self.spread = value,
            Message::Water(index) => self.water = index,
            Message::Sun(sun, on) => toggle(&mut self.sun, sun, on),
            Message::Function(function, on) => toggle(&mut self.functions, function, on),
            Message::EdiblePart(part, on) => toggle(&mut self.edible_parts, part, on),
            Message::Notes(action) => self.notes.perform(action),
            Message::ChooseImage => {
                self.choosing_image = true;
                return Output::ChooseImage;
            }
            Message::ImageChosen(result) => {
                self.choosing_image = false;
                match result {
                    Ok(Some(jpeg)) => {
                        self.preview = Some(Handle::from_bytes(jpeg.clone()));
                        self.image = ImageChange::Replace(jpeg);
                        self.error = None;
                    }
                    Ok(None) => {}
                    Err(why) => self.error = Some(fl!("editor-image-error", error = why)),
                }
            }
            Message::RemoveImage => {
                self.preview = None;
                self.image = ImageChange::Remove;
            }
            Message::Save => match self.build() {
                Ok(plant) => return Output::Save(Box::new(plant), self.image.clone()),
                Err(why) => self.error = Some(why),
            },
            Message::Cancel => return Output::Cancel,
            Message::Delete => {
                if let Some(id) = self.id {
                    return Output::Delete(id);
                }
            }
        }
        Output::None
    }

    /// Shows an error from saving the plant.
    pub fn set_error(&mut self, why: String) {
        self.error = Some(why);
    }

    /// Validates the form and builds the plant to save.
    fn build(&self) -> Result<Plant, String> {
        let common_name = self.common_name.trim();
        if common_name.is_empty() {
            return Err(fl!("editor-error-name"));
        }

        let zones = match (self.zone_min, self.zone_max) {
            (0, 0) => None,
            (0, _) | (_, 0) => return Err(fl!("editor-error-zones-both")),
            (min, max) if min > max => return Err(fl!("editor-error-zones-order")),
            (min, max) => Some((zone(min), zone(max))),
        };

        Ok(Plant {
            id: self.id.unwrap_or_default(),
            common_name: common_name.to_string(),
            scientific_name: self.scientific_name.trim().to_string(),
            family: self.family.trim().to_string(),
            layer: Layer::ALL[self.layer],
            lifecycle: Lifecycle::ALL[self.lifecycle],
            zones,
            height_m: parse_metres(&self.height, || fl!("editor-error-height"))?,
            spread_m: parse_metres(&self.spread, || fl!("editor-error-spread"))?,
            sun: self.sun.iter().copied().collect(),
            water: self
                .water
                .checked_sub(1)
                .and_then(|i| Water::ALL.get(i).copied()),
            functions: self.functions.iter().copied().collect(),
            edible_parts: self.edible_parts.iter().copied().collect(),
            notes: self.notes.text().trim().to_string(),
            builtin: self.builtin,
            has_image: false,
            hidden: false,
        })
    }

    pub fn view(&self) -> Element<'_, Message> {
        let notes = text_editor::text_editor(&self.notes)
            .on_action(Message::Notes)
            .height(Length::Fixed(140.0));

        let mut content =
            widget::column::with_capacity(10).spacing(cosmic::theme::spacing().space_m);
        if let Some(why) = &self.error {
            content =
                content.push(widget::text::body(why.as_str()).class(cosmic::theme::Text::Accent));
        }

        content
            .push(self.image_section())
            .push(self.names_section())
            .push(heading(fl!("section-growing")))
            .push(self.growing_section())
            .push(heading(fl!("section-uses")))
            .push(self.uses_section())
            .push(heading(fl!("section-notes")))
            .push(notes)
            .into()
    }

    fn image_section(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut image_buttons = widget::row::with_capacity(2)
            .spacing(spacing.space_xs)
            .push(
                widget::button::standard(if self.preview.is_some() {
                    fl!("editor-image-change")
                } else {
                    fl!("editor-image-choose")
                })
                .on_press_maybe((!self.choosing_image).then_some(Message::ChooseImage)),
            );
        if self.preview.is_some() {
            image_buttons = image_buttons.push(
                widget::button::standard(fl!("editor-image-remove")).on_press(Message::RemoveImage),
            );
        }
        let mut image = widget::column::with_capacity(2).spacing(spacing.space_xs);
        if let Some(handle) = &self.preview {
            image = image.push(
                widget::image(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .height(Length::Fixed(200.0))
                    .width(Length::Fill),
            );
        }
        image.push(image_buttons).into()
    }

    fn names_section(&self) -> Element<'_, Message> {
        widget::column::with_capacity(3)
            .spacing(cosmic::theme::spacing().space_xs)
            .push(field(
                fl!("field-common-name"),
                widget::text_input("", &self.common_name).on_input(Message::CommonName),
            ))
            .push(field(
                fl!("field-scientific-name"),
                widget::text_input("", &self.scientific_name).on_input(Message::ScientificName),
            ))
            .push(field(
                fl!("field-family"),
                widget::text_input("", &self.family).on_input(Message::Family),
            ))
            .into()
    }

    fn growing_section(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let layer_lifecycle = widget::row::with_capacity(2)
            .spacing(spacing.space_s)
            .push(field(
                fl!("field-layer"),
                widget::dropdown(&self.layer_options, Some(self.layer), Message::Layer),
            ))
            .push(field(
                fl!("field-lifecycle"),
                widget::dropdown(
                    &self.lifecycle_options,
                    Some(self.lifecycle),
                    Message::Lifecycle,
                ),
            ));

        let zones = field(
            fl!("field-zones"),
            widget::row::with_capacity(3)
                .spacing(spacing.space_xs)
                .align_y(Alignment::Center)
                .push(widget::dropdown(
                    &self.zone_options,
                    Some(self.zone_min),
                    Message::ZoneMin,
                ))
                .push(widget::text::body(fl!("editor-zones-to")))
                .push(widget::dropdown(
                    &self.zone_options,
                    Some(self.zone_max),
                    Message::ZoneMax,
                )),
        );

        let size = widget::row::with_capacity(2)
            .spacing(spacing.space_s)
            .push(field(
                fl!("editor-height-metres"),
                widget::text_input("", &self.height)
                    .on_input(Message::Height)
                    .width(Length::Fixed(100.0)),
            ))
            .push(field(
                fl!("editor-spread-metres"),
                widget::text_input("", &self.spread)
                    .on_input(Message::Spread)
                    .width(Length::Fixed(100.0)),
            ));

        let sun = field(
            fl!("field-sun"),
            checkboxes(Sun::ALL, &self.sun, Sun::label, Message::Sun),
        );

        let water = field(
            fl!("field-water"),
            widget::dropdown(&self.water_options, Some(self.water), Message::Water),
        );

        widget::column::with_capacity(5)
            .spacing(spacing.space_s)
            .push(layer_lifecycle)
            .push(zones)
            .push(size)
            .push(sun)
            .push(water)
            .into()
    }

    fn uses_section(&self) -> Element<'_, Message> {
        widget::column::with_capacity(2)
            .spacing(cosmic::theme::spacing().space_s)
            .push(field(
                fl!("field-functions"),
                checkboxes(
                    Function::ALL,
                    &self.functions,
                    Function::label,
                    Message::Function,
                ),
            ))
            .push(field(
                fl!("field-edible-parts"),
                checkboxes(
                    EdiblePart::ALL,
                    &self.edible_parts,
                    EdiblePart::label,
                    Message::EdiblePart,
                ),
            ))
            .into()
    }

    /// Buttons shown at the bottom of the drawer.
    pub fn footer(&self) -> Element<'_, Message> {
        let spacing = cosmic::theme::spacing();
        let mut row = widget::row::with_capacity(4)
            .spacing(spacing.space_xs)
            .align_y(Alignment::Center);

        if !self.is_new() {
            row = row
                .push(widget::button::destructive(fl!("plant-delete")).on_press(Message::Delete));
        }

        row.push(widget::space::horizontal())
            .push(widget::button::standard(fl!("cancel")).on_press(Message::Cancel))
            .push(widget::button::suggested(fl!("save")).on_press(Message::Save))
            .into()
    }
}

/// The position of `value` in `all`, or 0 if it isn't there.
fn index_of<T: Copy + PartialEq>(all: &[T], value: T) -> usize {
    all.iter().position(|v| *v == value).unwrap_or(0)
}

fn toggle<T: Ord>(set: &mut BTreeSet<T>, value: T, on: bool) {
    if on {
        set.insert(value);
    } else {
        set.remove(&value);
    }
}

/// Converts a zone dropdown index (1-based) to a zone number.
fn zone(index: usize) -> u8 {
    u8::try_from(index).unwrap_or(MAX_ZONE)
}

/// Parses an optional size in metres, accepting a comma as the decimal separator.
fn parse_metres(value: &str, error: impl Fn() -> String) -> Result<Option<f32>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    match value.replace(',', ".").parse::<f32>() {
        Ok(metres) if metres.is_finite() && metres >= 0.0 => Ok(Some(metres)),
        _ => Err(error()),
    }
}

/// A labelled form field.
fn field<'a>(label: String, control: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    widget::column::with_capacity(2)
        .spacing(cosmic::theme::spacing().space_xxs)
        .push(widget::text::caption(label))
        .push(control)
        .into()
}

fn heading<'a>(label: String) -> Element<'a, Message> {
    widget::text::heading(label).into()
}

/// A wrapping group of checkboxes, one per value.
fn checkboxes<'a, T: Copy + Ord + 'static>(
    all: &'static [T],
    checked: &BTreeSet<T>,
    label: fn(T) -> String,
    message: fn(T, bool) -> Message,
) -> Element<'a, Message> {
    let boxes = all
        .iter()
        .map(|&value| {
            widget::checkbox(checked.contains(&value))
                .label(label(value))
                .on_toggle(move |on| message(value, on))
                .into()
        })
        .collect();

    widget::flex_row(boxes)
        .row_spacing(cosmic::theme::spacing().space_xs)
        .column_spacing(cosmic::theme::spacing().space_s)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metres_accept_commas_and_blanks() {
        let error = || "bad".to_string();
        assert_eq!(parse_metres("", error), Ok(None));
        assert_eq!(parse_metres(" 2,5 ", error), Ok(Some(2.5)));
        assert_eq!(parse_metres("3", error), Ok(Some(3.0)));
        assert!(parse_metres("-1", error).is_err());
        assert!(parse_metres("tall", error).is_err());
    }

    #[test]
    fn editing_round_trips_a_plant() {
        let mut plant = Plant::new();
        plant.id = 7;
        plant.common_name = "Comfrey".into();
        plant.zones = Some((4, 9));
        plant.height_m = Some(1.0);
        plant.sun = vec![Sun::Full, Sun::Partial];
        plant.water = Some(Water::Medium);
        plant.functions = vec![Function::DynamicAccumulator, Function::ChopAndDrop];
        plant.notes = "Cut often.".into();

        let built = PlantEditor::edit(&plant, None).build().unwrap();
        assert_eq!(built, plant);
    }

    #[test]
    fn validation_rejects_bad_input() {
        let mut editor = PlantEditor::new();
        assert!(editor.build().is_err(), "a name is required");

        editor.common_name = "Test".into();
        editor.zone_min = 7;
        assert!(editor.build().is_err(), "both zones are required");

        editor.zone_max = 5;
        assert!(editor.build().is_err(), "zones must be in order");

        editor.zone_max = 9;
        assert_eq!(editor.build().unwrap().zones, Some((7, 9)));
    }
}
