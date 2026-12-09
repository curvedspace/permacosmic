// SPDX-License-Identifier: MPL-2.0

//! Plant guilds: groups of plants that support each other, and analysis of the roles a
//! guild covers.

use crate::plant::{Function, Layer, Plant};
use std::collections::HashMap;

/// The roles a well-rounded guild should fill, in the order they are shown.
pub const KEY_ROLES: &[Function] = &[
    Function::NitrogenFixer,
    Function::DynamicAccumulator,
    Function::Pollinator,
    Function::Insectary,
    Function::GroundCover,
    Function::ChopAndDrop,
];

/// How many suggestions to offer for each missing role.
const SUGGESTIONS_PER_ROLE: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guild {
    pub id: i64,
    pub name: String,
    pub notes: String,
    pub members: Vec<GuildMember>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuildMember {
    pub plant_id: i64,
    pub quantity: u32,
    /// Whether this is the guild's central plant. At most one member is central.
    pub central: bool,
}

impl Guild {
    /// The central member's plant id, if one is set.
    #[must_use]
    pub fn central(&self) -> Option<i64> {
        self.members
            .iter()
            .find(|member| member.central)
            .map(|member| member.plant_id)
    }

    #[must_use]
    pub fn contains(&self, plant_id: i64) -> bool {
        self.members
            .iter()
            .any(|member| member.plant_id == plant_id)
    }

    /// Adds a plant if it isn't already a member. The first plant becomes central.
    pub fn add(&mut self, plant_id: i64) {
        if !self.contains(plant_id) {
            let central = self.members.is_empty();
            self.members.push(GuildMember {
                plant_id,
                quantity: 1,
                central,
            });
        }
    }

    pub fn remove(&mut self, plant_id: i64) {
        self.members.retain(|member| member.plant_id != plant_id);
    }

    pub fn set_quantity(&mut self, plant_id: i64, quantity: u32) {
        if let Some(member) = self.members.iter_mut().find(|m| m.plant_id == plant_id) {
            member.quantity = quantity.max(1);
        }
    }

    /// Makes a member the central plant, or clears it if it was already central.
    pub fn toggle_central(&mut self, plant_id: i64) {
        let was_central = self.central() == Some(plant_id);
        for member in &mut self.members {
            member.central = !was_central && member.plant_id == plant_id;
        }
    }
}

/// What a guild provides and lacks.
#[derive(Debug, Default, PartialEq)]
pub struct Analysis {
    /// For each key role, the members that fill it.
    pub roles: Vec<(Function, Vec<i64>)>,
    /// For each layer, the members in it.
    pub layers: Vec<(Layer, Vec<i64>)>,
    /// The hardiness zones every member with known zones can grow in.
    pub zones: Zones,
    /// For each unfilled key role, plants that could fill it.
    pub suggestions: HashMap<Function, Vec<i64>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zones {
    /// No member has known hardiness zones.
    #[default]
    Unknown,
    /// Every member with known zones grows in this range.
    Shared(u8, u8),
    /// No single zone suits every member.
    Conflict,
}

impl Zones {
    fn overlaps(self, zones: Option<(u8, u8)>) -> bool {
        match (self, zones) {
            (Self::Shared(min, max), Some((lo, hi))) => lo <= max && min <= hi,
            _ => true,
        }
    }
}

/// Analyses a guild against the plant database.
///
/// `plants` must contain every member; it is also the pool that suggestions come from
/// (hidden plants are never suggested).
#[must_use]
pub fn analyse(guild: &Guild, plants: &[Plant]) -> Analysis {
    let by_id: HashMap<i64, &Plant> = plants.iter().map(|plant| (plant.id, plant)).collect();
    let members: Vec<&Plant> = guild
        .members
        .iter()
        .filter_map(|member| by_id.get(&member.plant_id).copied())
        .collect();

    let ids_where = |test: &dyn Fn(&Plant) -> bool| -> Vec<i64> {
        members
            .iter()
            .filter(|plant| test(plant))
            .map(|plant| plant.id)
            .collect()
    };

    let roles: Vec<(Function, Vec<i64>)> = KEY_ROLES
        .iter()
        .map(|&role| (role, ids_where(&|plant| plant.functions.contains(&role))))
        .collect();

    let layers = Layer::ALL
        .iter()
        .map(|&layer| (layer, ids_where(&|plant| plant.layer == layer)))
        .collect();

    let zones =
        members
            .iter()
            .filter_map(|plant| plant.zones)
            .fold(Zones::Unknown, |shared, (lo, hi)| match shared {
                Zones::Unknown => Zones::Shared(lo, hi),
                Zones::Shared(min, max) if lo.max(min) <= hi.min(max) => {
                    Zones::Shared(lo.max(min), hi.min(max))
                }
                Zones::Shared(..) | Zones::Conflict => Zones::Conflict,
            });

    let suggestions = roles
        .iter()
        .filter(|(_, filled_by)| filled_by.is_empty())
        .map(|&(role, _)| {
            let mut candidates = plants
                .iter()
                .filter(|plant| {
                    !plant.hidden
                        && !guild.contains(plant.id)
                        && plant.functions.contains(&role)
                        && zones.overlaps(plant.zones)
                })
                // Prefer perennials, then plants that fill more of the missing roles.
                .map(|plant| {
                    let missing_filled = roles
                        .iter()
                        .filter(|(r, by)| by.is_empty() && plant.functions.contains(r))
                        .count();
                    (plant, missing_filled)
                })
                .collect::<Vec<_>>();
            candidates.sort_by(|(a, a_score), (b, b_score)| {
                let perennial = |p: &Plant| p.lifecycle == crate::plant::Lifecycle::Perennial;
                perennial(b)
                    .cmp(&perennial(a))
                    .then(b_score.cmp(a_score))
                    .then_with(|| a.common_name.cmp(&b.common_name))
            });
            let ids = candidates
                .into_iter()
                .take(SUGGESTIONS_PER_ROLE)
                .map(|(plant, _)| plant.id)
                .collect();
            (role, ids)
        })
        .collect();

    Analysis {
        roles,
        layers,
        zones,
        suggestions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plant::Lifecycle;

    fn plant(id: i64, functions: &[Function], zones: Option<(u8, u8)>) -> Plant {
        let mut plant = Plant::new();
        plant.id = id;
        plant.common_name = format!("Plant {id}");
        plant.functions = functions.to_vec();
        plant.zones = zones;
        plant
    }

    fn guild(ids: &[i64]) -> Guild {
        let mut guild = Guild {
            id: 1,
            name: "Test".into(),
            notes: String::new(),
            members: Vec::new(),
        };
        for &id in ids {
            guild.add(id);
        }
        guild
    }

    #[test]
    fn first_member_is_central_and_central_can_move() {
        let mut guild = guild(&[1, 2]);
        assert_eq!(guild.central(), Some(1));
        guild.toggle_central(2);
        assert_eq!(guild.central(), Some(2));
        assert_eq!(guild.members.iter().filter(|m| m.central).count(), 1);
        guild.toggle_central(2);
        assert_eq!(guild.central(), None);
    }

    #[test]
    fn adding_twice_keeps_one_member() {
        let mut guild = guild(&[1]);
        guild.add(1);
        assert_eq!(guild.members.len(), 1);
    }

    #[test]
    fn roles_and_zones_are_analysed() {
        let plants = [
            plant(1, &[Function::Food], Some((4, 8))),
            plant(2, &[Function::NitrogenFixer], Some((3, 7))),
            plant(3, &[Function::Pollinator], None),
        ];
        let analysis = analyse(&guild(&[1, 2, 3]), &plants);

        assert_eq!(analysis.roles[0], (Function::NitrogenFixer, vec![2]));
        assert_eq!(analysis.zones, Zones::Shared(4, 7));
        assert!(!analysis.suggestions.contains_key(&Function::NitrogenFixer));
    }

    #[test]
    fn zone_conflicts_are_detected() {
        let plants = [plant(1, &[], Some((3, 5))), plant(2, &[], Some((7, 10)))];
        assert_eq!(analyse(&guild(&[1, 2]), &plants).zones, Zones::Conflict);
    }

    #[test]
    fn suggestions_fit_the_zones_and_skip_members_and_hidden_plants() {
        let mut hidden = plant(5, &[Function::NitrogenFixer], Some((4, 8)));
        hidden.hidden = true;
        let mut annual = plant(6, &[Function::NitrogenFixer], None);
        annual.lifecycle = Lifecycle::Annual;
        let plants = [
            plant(1, &[Function::Food], Some((4, 8))),
            plant(2, &[Function::NitrogenFixer], Some((9, 11))), // too warm
            plant(3, &[Function::NitrogenFixer], Some((3, 6))),
            plant(
                4,
                &[Function::NitrogenFixer, Function::Pollinator],
                Some((5, 9)),
            ),
            hidden,
            annual,
        ];
        let analysis = analyse(&guild(&[1]), &plants);

        // Perennials first, preferring plants that fill more missing roles.
        assert_eq!(
            analysis.suggestions[&Function::NitrogenFixer],
            vec![4, 3, 6]
        );
    }
}
