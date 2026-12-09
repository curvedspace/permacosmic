// SPDX-License-Identifier: MPL-2.0

//! Pieces shared by the editor forms.

use crate::fl;
use crate::homestead::{Area, Planting};
use crate::plant::Plant;
use cosmic::prelude::*;
use cosmic::widget;
use jiff::civil::Date;

/// A labelled form field.
pub fn field<'a, M: 'a>(label: String, control: impl Into<Element<'a, M>>) -> Element<'a, M> {
    widget::column::with_capacity(2)
        .spacing(cosmic::theme::spacing().space_xxs)
        .push(widget::text::caption(label))
        .push(control)
        .into()
}

/// Parses an optional ISO date: `Ok(None)` when blank, `Err` when invalid.
pub fn parse_date(value: &str) -> Result<Option<Date>, ()> {
    let value = value.trim();
    if value.is_empty() {
        Ok(None)
    } else {
        value.parse::<Date>().map(Some).map_err(|_| ())
    }
}

/// A planting that a task or journal entry can be linked to.
#[derive(Clone, Debug)]
pub struct PlantingChoice {
    pub id: i64,
    pub area_id: i64,
    pub plant_id: i64,
    pub label: String,
}

/// Linked area and planting dropdowns. The plantings offered follow the chosen area,
/// and choosing a planting chooses its area.
pub struct PlantingPicker {
    /// Dropdown index; 0 means no area.
    area: usize,
    area_ids: Vec<i64>,
    area_options: Vec<String>,
    /// Dropdown index into `planting_ids`; 0 means no planting.
    planting: usize,
    plantings: Vec<PlantingChoice>,
    planting_ids: Vec<i64>,
    planting_options: Vec<String>,
}

impl PlantingPicker {
    pub fn new(
        areas: &[Area],
        plantings: Vec<PlantingChoice>,
        area_id: Option<i64>,
        planting_id: Option<i64>,
    ) -> Self {
        let area_ids: Vec<i64> = areas.iter().map(|area| area.id).collect();
        let mut picker = Self {
            area: area_id
                .and_then(|id| area_ids.iter().position(|a| *a == id))
                .map_or(0, |i| i + 1),
            area_options: std::iter::once(fl!("value-none"))
                .chain(areas.iter().map(|area| area.name.clone()))
                .collect(),
            area_ids,
            planting: 0,
            plantings,
            planting_ids: Vec::new(),
            planting_options: Vec::new(),
        };
        picker.refresh_plantings(planting_id);
        picker
    }

    pub fn area_id(&self) -> Option<i64> {
        self.area
            .checked_sub(1)
            .and_then(|i| self.area_ids.get(i).copied())
    }

    pub fn planting_id(&self) -> Option<i64> {
        self.planting
            .checked_sub(1)
            .and_then(|i| self.planting_ids.get(i).copied())
    }

    /// The chosen planting.
    pub fn planting(&self) -> Option<&PlantingChoice> {
        let id = self.planting_id()?;
        self.plantings.iter().find(|p| p.id == id)
    }

    pub fn select_area(&mut self, index: usize) {
        let planting = self.planting_id();
        self.area = index;
        self.refresh_plantings(planting);
    }

    pub fn select_planting(&mut self, index: usize) {
        self.planting = index;
        // Linking a planting implies its area.
        if let Some(choice) = self.planting()
            && let Some(i) = self.area_ids.iter().position(|a| *a == choice.area_id)
        {
            let id = choice.id;
            self.area = i + 1;
            self.refresh_plantings(Some(id));
        }
    }

    /// Rebuilds the planting choices for the selected area, keeping `selected` if it is
    /// still among them.
    fn refresh_plantings(&mut self, selected: Option<i64>) {
        let area = self.area_id();
        let choices: Vec<&PlantingChoice> = self
            .plantings
            .iter()
            .filter(|p| area.is_none_or(|area| p.area_id == area))
            .collect();
        self.planting_ids = choices.iter().map(|p| p.id).collect();
        self.planting_options = std::iter::once(fl!("value-none"))
            .chain(choices.iter().map(|p| p.label.clone()))
            .collect();
        self.planting = selected
            .and_then(|id| self.planting_ids.iter().position(|p| *p == id))
            .map_or(0, |i| i + 1);
    }

    /// The area and planting fields.
    pub fn view<M: Clone + 'static>(
        &self,
        on_area: fn(usize) -> M,
        on_planting: fn(usize) -> M,
    ) -> [Element<'_, M>; 2] {
        [
            field(
                fl!("task-area"),
                widget::dropdown(&self.area_options, Some(self.area), on_area),
            ),
            field(
                fl!("task-planting"),
                widget::dropdown(&self.planting_options, Some(self.planting), on_planting),
            ),
        ]
    }
}

/// A month's name, from 1 for January.
pub fn month_label(month: i8) -> String {
    match month {
        1 => fl!("month-1"),
        2 => fl!("month-2"),
        3 => fl!("month-3"),
        4 => fl!("month-4"),
        5 => fl!("month-5"),
        6 => fl!("month-6"),
        7 => fl!("month-7"),
        8 => fl!("month-8"),
        9 => fl!("month-9"),
        10 => fl!("month-10"),
        11 => fl!("month-11"),
        _ => fl!("month-12"),
    }
}

/// A month and year, such as "December 2026".
pub fn month_title(date: Date) -> String {
    fl!(
        "calendar-month",
        month = month_label(date.month()),
        year = date.year().to_string()
    )
}

/// A full date, such as "9 December 2026".
pub fn long_date(date: Date) -> String {
    fl!(
        "date-long",
        day = date.day(),
        month = month_label(date.month()),
        year = date.year().to_string()
    )
}

/// A planting's display name: its plant's name and its variety.
pub fn planting_label(planting: &Planting, plants: &[Plant]) -> String {
    let name = plants
        .iter()
        .find(|plant| plant.id == planting.plant_id)
        .map_or("", |plant| plant.common_name.as_str());
    if planting.variety.is_empty() {
        name.to_string()
    } else {
        format!("{name} '{}'", planting.variety)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn areas() -> Vec<Area> {
        (1..=2)
            .map(|id| Area {
                id,
                ..Area::new(format!("Area {id}"))
            })
            .collect()
    }

    pub fn plantings() -> Vec<PlantingChoice> {
        vec![
            PlantingChoice {
                id: 10,
                area_id: 1,
                plant_id: 100,
                label: "Apple".into(),
            },
            PlantingChoice {
                id: 20,
                area_id: 2,
                plant_id: 200,
                label: "Fig".into(),
            },
        ]
    }

    #[test]
    fn plantings_follow_the_area() {
        let mut picker = PlantingPicker::new(&areas(), plantings(), None, None);
        assert_eq!(picker.planting_ids, vec![10, 20], "no area: every planting");

        picker.select_area(1);
        assert_eq!(picker.planting_ids, vec![10]);

        // Choosing a planting with no area selected picks its area.
        picker.select_area(0);
        picker.select_planting(2);
        assert_eq!(picker.area_id(), Some(2));
        assert_eq!(picker.planting_id(), Some(20));
        assert_eq!(picker.planting_ids, vec![20]);
        assert_eq!(picker.planting().map(|p| p.plant_id), Some(200));
    }

    #[test]
    fn dates_parse() {
        assert_eq!(parse_date(" "), Ok(None));
        assert_eq!(
            parse_date("2026-12-09"),
            Ok(Some(jiff::civil::date(2026, 12, 9)))
        );
        assert_eq!(parse_date("soon"), Err(()));
    }
}
