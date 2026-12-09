// SPDX-License-Identifier: MPL-2.0

//! The garden journal: dated observations, harvests and photos.

use crate::plant::vocabulary;
use jiff::civil::Date;

vocabulary! {
    /// What a journal entry records.
    EntryKind {
        Observation => "observation", "entry-kind-observation";
        Harvest => "harvest", "entry-kind-harvest";
        Problem => "problem", "entry-kind-problem";
        Weather => "weather", "entry-kind-weather";
        Note => "note", "entry-kind-note";
    }
}

vocabulary! {
    /// The unit a harvest is measured in.
    YieldUnit {
        Kilograms => "kg", "unit-kg";
        Grams => "g", "unit-g";
        Items => "items", "unit-items";
        Bunches => "bunches", "unit-bunches";
        Litres => "l", "unit-l";
    }
}

impl YieldUnit {
    /// The unit harvests are added up in: grams count towards kilograms.
    #[must_use]
    pub fn total_unit(self) -> Self {
        match self {
            Self::Grams => Self::Kilograms,
            unit => unit,
        }
    }

    /// Converts an amount in this unit to [`Self::total_unit`].
    #[must_use]
    pub fn to_total(self, amount: f64) -> f64 {
        match self {
            Self::Grams => amount / 1000.0,
            _ => amount,
        }
    }
}

/// A photo attached to a journal entry, identified by its database id.
pub type PhotoId = i64;

#[derive(Clone, Debug, PartialEq)]
pub struct JournalEntry {
    pub id: i64,
    pub date: Date,
    pub kind: EntryKind,
    pub text: String,
    pub area_id: Option<i64>,
    pub planting_id: Option<i64>,
    /// The planting's plant, kept so harvests still count if the planting is removed.
    pub plant_id: Option<i64>,
    /// How much was harvested; only meaningful for harvests.
    pub amount: Option<f64>,
    pub unit: YieldUnit,
    /// Photos in display order.
    pub photos: Vec<PhotoId>,
}

impl JournalEntry {
    #[must_use]
    pub fn new(date: Date) -> Self {
        Self {
            id: 0,
            date,
            kind: EntryKind::Observation,
            text: String::new(),
            area_id: None,
            planting_id: None,
            plant_id: None,
            amount: None,
            unit: YieldUnit::Kilograms,
            photos: Vec::new(),
        }
    }

    /// The harvested amount, for harvests that recorded one.
    #[must_use]
    pub fn harvest(&self) -> Option<(f64, YieldUnit)> {
        (self.kind == EntryKind::Harvest)
            .then_some(self.amount)
            .flatten()
            .map(|amount| (amount, self.unit))
    }

    /// Whether the entry's text contains `query`, ignoring case.
    #[must_use]
    pub fn matches(&self, query: &str) -> bool {
        self.text.to_lowercase().contains(&query.to_lowercase())
    }
}

/// A photo chosen for an entry but not yet saved.
#[derive(Clone, Debug)]
pub struct NewPhoto {
    pub data: Vec<u8>,
    pub thumbnail: Vec<u8>,
}

/// The total harvested from one plant in a year.
#[derive(Clone, Debug, PartialEq)]
pub struct HarvestTotal {
    /// `None` for harvests not linked to a plant.
    pub plant_id: Option<i64>,
    pub unit: YieldUnit,
    pub amount: f64,
    pub harvests: usize,
}

/// Adds up the year's harvests per plant and unit, largest first within each unit.
#[must_use]
pub fn harvest_totals(entries: &[JournalEntry], year: i16) -> Vec<HarvestTotal> {
    let mut totals: Vec<HarvestTotal> = Vec::new();
    for entry in entries.iter().filter(|e| e.date.year() == year) {
        let Some((amount, unit)) = entry.harvest() else {
            continue;
        };
        let total_unit = unit.total_unit();
        let amount = unit.to_total(amount);
        match totals
            .iter_mut()
            .find(|t| t.plant_id == entry.plant_id && t.unit == total_unit)
        {
            Some(total) => {
                total.amount += amount;
                total.harvests += 1;
            }
            None => totals.push(HarvestTotal {
                plant_id: entry.plant_id,
                unit: total_unit,
                amount,
                harvests: 1,
            }),
        }
    }
    totals.sort_by(|a, b| a.unit.cmp(&b.unit).then(b.amount.total_cmp(&a.amount)));
    totals
}

/// Adds up the harvests among `entries` per unit, in unit order.
#[must_use]
pub fn total_harvest<'a>(
    entries: impl IntoIterator<Item = &'a JournalEntry>,
) -> Vec<(YieldUnit, f64)> {
    let mut totals: Vec<(YieldUnit, f64)> = Vec::new();
    for (amount, unit) in entries.into_iter().filter_map(JournalEntry::harvest) {
        let unit_total = unit.total_unit();
        let amount = unit.to_total(amount);
        match totals.iter_mut().find(|(u, _)| *u == unit_total) {
            Some((_, total)) => *total += amount,
            None => totals.push((unit_total, amount)),
        }
    }
    totals.sort_by_key(|(unit, _)| *unit);
    totals
}

/// Formats an amount without needless decimals: `2`, `2.5`, `0.25`.
#[must_use]
pub fn format_amount(amount: f64) -> String {
    let rounded = (amount * 100.0).round() / 100.0;
    let text = format!("{rounded:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn harvest(day: Date, plant_id: Option<i64>, amount: f64, unit: YieldUnit) -> JournalEntry {
        JournalEntry {
            kind: EntryKind::Harvest,
            plant_id,
            amount: Some(amount),
            unit,
            ..JournalEntry::new(day)
        }
    }

    #[test]
    fn only_harvests_have_amounts() {
        let mut entry = harvest(date(2026, 8, 1), Some(1), 2.0, YieldUnit::Kilograms);
        assert_eq!(entry.harvest(), Some((2.0, YieldUnit::Kilograms)));
        entry.kind = EntryKind::Observation;
        assert_eq!(entry.harvest(), None);
    }

    #[test]
    fn totals_add_up_per_plant_and_unit() {
        let entries = vec![
            harvest(date(2026, 8, 1), Some(1), 2.0, YieldUnit::Kilograms),
            harvest(date(2026, 8, 9), Some(1), 500.0, YieldUnit::Grams),
            harvest(date(2026, 9, 1), Some(2), 5.0, YieldUnit::Kilograms),
            harvest(date(2026, 9, 2), Some(2), 12.0, YieldUnit::Items),
            harvest(date(2026, 9, 3), None, 1.0, YieldUnit::Kilograms),
            harvest(date(2025, 9, 1), Some(1), 9.0, YieldUnit::Kilograms),
            JournalEntry::new(date(2026, 9, 4)),
        ];
        let totals = harvest_totals(&entries, 2026);
        let summary: Vec<_> = totals
            .iter()
            .map(|t| (t.plant_id, t.unit, t.amount, t.harvests))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Some(2), YieldUnit::Kilograms, 5.0, 1),
                (Some(1), YieldUnit::Kilograms, 2.5, 2),
                (None, YieldUnit::Kilograms, 1.0, 1),
                (Some(2), YieldUnit::Items, 12.0, 1),
            ]
        );
    }

    #[test]
    fn total_harvest_spans_years() {
        let entries = [
            harvest(date(2025, 8, 1), Some(1), 2.0, YieldUnit::Kilograms),
            harvest(date(2026, 8, 1), Some(1), 250.0, YieldUnit::Grams),
            harvest(date(2026, 8, 2), Some(1), 3.0, YieldUnit::Items),
            JournalEntry::new(date(2026, 8, 3)),
        ];
        assert_eq!(
            total_harvest(&entries),
            vec![(YieldUnit::Kilograms, 2.25), (YieldUnit::Items, 3.0)]
        );
    }

    #[test]
    fn amounts_are_formatted_compactly() {
        assert_eq!(format_amount(2.0), "2");
        assert_eq!(format_amount(2.5), "2.5");
        assert_eq!(format_amount(0.254), "0.25");
        assert_eq!(format_amount(1234.0), "1234");
    }
}
