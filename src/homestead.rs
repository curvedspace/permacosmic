// SPDX-License-Identifier: MPL-2.0

//! The user's homestead: areas such as beds and orchards, and what is planted in them.

use crate::fl;
use crate::plant::{Plant, Sun, vocabulary};
use jiff::civil::Date;

vocabulary! {
    /// What kind of place an area is.
    AreaKind {
        Bed => "bed", "area-kind-bed";
        Orchard => "orchard", "area-kind-orchard";
        FoodForest => "food_forest", "area-kind-food-forest";
        Greenhouse => "greenhouse", "area-kind-greenhouse";
        Containers => "containers", "area-kind-containers";
        Hedgerow => "hedgerow", "area-kind-hedgerow";
        Pasture => "pasture", "area-kind-pasture";
        Other => "other", "area-kind-other";
    }
}

vocabulary! {
    /// Where a planting is in its life.
    PlantingStatus {
        Planned => "planned", "planting-status-planned";
        Growing => "growing", "planting-status-growing";
        Finished => "finished", "planting-status-finished";
        Died => "died", "planting-status-died";
    }
}

impl PlantingStatus {
    /// Whether the planting is planned or in the ground.
    #[must_use]
    pub fn is_current(self) -> bool {
        matches!(self, Self::Planned | Self::Growing)
    }
}

/// The highest permaculture zone (5: wilderness).
pub const MAX_PERMACULTURE_ZONE: u8 = 5;

/// The localized description of a permaculture zone.
#[must_use]
pub fn permaculture_zone_label(zone: u8) -> String {
    match zone {
        0 => fl!("perm-zone-0"),
        1 => fl!("perm-zone-1"),
        2 => fl!("perm-zone-2"),
        3 => fl!("perm-zone-3"),
        4 => fl!("perm-zone-4"),
        _ => fl!("perm-zone-5"),
    }
}

/// A place on the homestead where things are planted.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub id: i64,
    pub name: String,
    pub kind: AreaKind,
    /// Permaculture zone, 0 (the house) to 5 (wilderness).
    pub permaculture_zone: Option<u8>,
    pub size_m2: Option<f32>,
    pub sun: Option<Sun>,
    pub notes: String,
}

impl Area {
    #[must_use]
    pub fn new(name: String) -> Self {
        Self {
            id: 0,
            name,
            kind: AreaKind::Bed,
            permaculture_zone: None,
            size_m2: None,
            sun: None,
            notes: String::new(),
        }
    }
}

/// A plant growing (or planned) in an area.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planting {
    pub id: i64,
    pub area_id: i64,
    pub plant_id: i64,
    /// The guild this planting was added as part of, if any.
    pub guild_id: Option<i64>,
    /// Cultivar or variety, e.g. 'Honeycrisp'.
    pub variety: String,
    pub quantity: u32,
    pub status: PlantingStatus,
    pub planted_on: Option<Date>,
    pub notes: String,
}

impl Planting {
    #[must_use]
    pub fn new(area_id: i64, plant_id: i64) -> Self {
        Self {
            id: 0,
            area_id,
            plant_id,
            guild_id: None,
            variety: String::new(),
            quantity: 1,
            status: PlantingStatus::Planned,
            planted_on: None,
            notes: String::new(),
        }
    }
}

/// Everything stored about the homestead.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Homestead {
    /// The site's USDA hardiness zone.
    pub hardiness_zone: Option<u8>,
    pub areas: Vec<Area>,
    pub plantings: Vec<Planting>,
}

/// Whether a plant is known to be unsuited to the site's hardiness zone.
#[must_use]
pub fn outside_zone(plant: &Plant, site_zone: Option<u8>) -> bool {
    match (plant.zones, site_zone) {
        (Some((min, max)), Some(zone)) => zone < min || zone > max,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_warnings_need_both_zones() {
        let mut plant = Plant::new();
        assert!(!outside_zone(&plant, Some(6)));
        plant.zones = Some((4, 8));
        assert!(!outside_zone(&plant, None));
        assert!(!outside_zone(&plant, Some(4)));
        assert!(!outside_zone(&plant, Some(8)));
        assert!(outside_zone(&plant, Some(3)));
        assert!(outside_zone(&plant, Some(9)));
    }
}
