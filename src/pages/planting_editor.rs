// SPDX-License-Identifier: MPL-2.0

//! The form for editing a planting, shown in the context drawer.

use crate::fl;
use crate::homestead::{Area, Planting, PlantingStatus};
use cosmic::iced::{Alignment, Length};
use cosmic::prelude::*;
use cosmic::widget::{self, text_editor};
use jiff::civil::Date;

#[derive(Clone, Debug)]
pub enum Message {
    Variety(String),
    Quantity(u32),
    Status(usize),
    Area(usize),
    Date(String),
    Today,
    Notes(text_editor::Action),
    Save,
    Cancel,
    Delete,
}

/// What the homestead page should do in response to an editor message.
pub enum Output {
    None,
    Save(Planting),
    Cancel,
    Delete(i64),
}

pub struct PlantingEditor {
    planting: Planting,
    variety: String,
    quantity: u32,
    status: usize,
    area: usize,
    area_ids: Vec<i64>,
    area_options: Vec<String>,
    status_options: Vec<String>,
    date: String,
    notes: text_editor::Content,
    error: Option<String>,
}

impl PlantingEditor {
    pub fn new(planting: &Planting, areas: &[Area]) -> Self {
        let area_ids: Vec<i64> = areas.iter().map(|area| area.id).collect();
        Self {
            variety: planting.variety.clone(),
            quantity: planting.quantity,
            status: PlantingStatus::ALL
                .iter()
                .position(|status| *status == planting.status)
                .unwrap_or(0),
            area: area_ids
                .iter()
                .position(|id| *id == planting.area_id)
                .unwrap_or(0),
            area_ids,
            area_options: areas.iter().map(|area| area.name.clone()).collect(),
            status_options: PlantingStatus::ALL.iter().map(|s| s.label()).collect(),
            date: planting
                .planted_on
                .map_or_else(String::new, |date| date.to_string()),
            notes: text_editor::Content::with_text(&planting.notes),
            error: None,
            planting: planting.clone(),
        }
    }

    pub fn planting_id(&self) -> i64 {
        self.planting.id
    }

    pub fn plant_id(&self) -> i64 {
        self.planting.plant_id
    }

    pub fn guild_id(&self) -> Option<i64> {
        self.planting.guild_id
    }

    pub fn update(&mut self, message: Message) -> Output {
        match message {
            Message::Variety(variety) => self.variety = variety,
            Message::Quantity(quantity) => self.quantity = quantity.max(1),
            Message::Status(index) => self.status = index,
            Message::Area(index) => self.area = index,
            Message::Date(date) => self.date = date,
            Message::Today => {
                self.date = jiff::ZonedDateTime::now().date().to_string();
                // Recording a planting date usually means it's in the ground.
                if PlantingStatus::ALL[self.status] == PlantingStatus::Planned {
                    self.status = index_of_status(PlantingStatus::Growing);
                }
            }
            Message::Notes(action) => self.notes.perform(action),
            Message::Save => match self.build() {
                Ok(planting) => return Output::Save(planting),
                Err(why) => self.error = Some(why),
            },
            Message::Cancel => return Output::Cancel,
            Message::Delete => return Output::Delete(self.planting.id),
        }
        Output::None
    }

    fn build(&self) -> Result<Planting, String> {
        Ok(Planting {
            area_id: self
                .area_ids
                .get(self.area)
                .copied()
                .unwrap_or(self.planting.area_id),
            variety: self.variety.trim().to_string(),
            quantity: self.quantity,
            status: PlantingStatus::ALL[self.status],
            planted_on: parse_date(&self.date).map_err(|()| fl!("planting-error-date"))?,
            notes: self.notes.text().trim().to_string(),
            ..self.planting.clone()
        })
    }

    /// The form. `header` describes the plant (name, hardiness warning, guild).
    pub fn view<'a>(&'a self, header: Element<'a, Message>) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();

        let field = |label: String, control: Element<'a, Message>| -> Element<'a, Message> {
            widget::column::with_capacity(2)
                .spacing(spacing.space_xxs)
                .push(widget::text::caption(label))
                .push(control)
                .into()
        };

        let mut content = widget::column::with_capacity(8).spacing(spacing.space_m);
        if let Some(why) = &self.error {
            content =
                content.push(widget::text::body(why.as_str()).class(cosmic::theme::Text::Accent));
        }

        content
            .push(header)
            .push(field(
                fl!("planting-variety"),
                widget::text_input("", &self.variety)
                    .on_input(Message::Variety)
                    .into(),
            ))
            .push(
                widget::row::with_capacity(2)
                    .spacing(spacing.space_s)
                    .push(field(
                        fl!("planting-status"),
                        widget::dropdown(&self.status_options, Some(self.status), Message::Status)
                            .into(),
                    ))
                    .push(field(
                        fl!("planting-quantity"),
                        widget::spin_button(
                            self.quantity.to_string(),
                            fl!("planting-quantity"),
                            self.quantity,
                            1,
                            1,
                            9999,
                            Message::Quantity,
                        )
                        .into(),
                    )),
            )
            .push(field(
                fl!("planting-planted-on"),
                widget::row::with_capacity(2)
                    .spacing(spacing.space_xs)
                    .align_y(Alignment::Center)
                    .push(
                        widget::text_input("", &self.date)
                            .on_input(Message::Date)
                            .width(Length::Fixed(140.0)),
                    )
                    .push(widget::button::standard(fl!("planting-today")).on_press(Message::Today))
                    .into(),
            ))
            .push(field(
                fl!("planting-area"),
                widget::dropdown(&self.area_options, Some(self.area), Message::Area).into(),
            ))
            .push(field(
                fl!("section-notes"),
                text_editor::text_editor(&self.notes)
                    .on_action(Message::Notes)
                    .height(Length::Fixed(140.0))
                    .into(),
            ))
            .into()
    }

    /// Buttons shown at the bottom of the drawer.
    pub fn footer() -> Element<'static, Message> {
        widget::row::with_capacity(4)
            .spacing(cosmic::theme::spacing().space_xs)
            .align_y(Alignment::Center)
            .push(widget::button::destructive(fl!("planting-delete")).on_press(Message::Delete))
            .push(widget::space::horizontal())
            .push(widget::button::standard(fl!("cancel")).on_press(Message::Cancel))
            .push(widget::button::suggested(fl!("save")).on_press(Message::Save))
            .into()
    }
}

fn index_of_status(status: PlantingStatus) -> usize {
    PlantingStatus::ALL
        .iter()
        .position(|s| *s == status)
        .unwrap_or(0)
}

/// Parses an optional ISO date: `Ok(None)` when blank, `Err` when invalid.
fn parse_date(value: &str) -> Result<Option<Date>, ()> {
    let value = value.trim();
    if value.is_empty() {
        Ok(None)
    } else {
        value.parse::<Date>().map(Some).map_err(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn dates_are_optional_but_must_be_valid() {
        assert_eq!(parse_date(""), Ok(None));
        assert_eq!(parse_date(" 2026-04-15 "), Ok(Some(date(2026, 4, 15))));
        assert_eq!(parse_date("2026-02-30"), Err(()));
        assert_eq!(parse_date("April"), Err(()));
    }

    #[test]
    fn editing_round_trips_a_planting() {
        let areas = [Area::new("A".into()), Area::new("B".into())]
            .into_iter()
            .enumerate()
            .map(|(i, mut area)| {
                area.id = i64::try_from(i).unwrap() + 1;
                area
            })
            .collect::<Vec<_>>();
        let mut planting = Planting::new(2, 7);
        planting.id = 3;
        planting.variety = "Honeycrisp".into();
        planting.quantity = 2;
        planting.status = PlantingStatus::Growing;
        planting.planted_on = Some(date(2025, 11, 2));
        planting.notes = "On the slope.".into();

        let editor = PlantingEditor::new(&planting, &areas);
        assert_eq!(editor.build().unwrap(), planting);
    }
}
