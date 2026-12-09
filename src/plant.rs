// SPDX-License-Identifier: MPL-2.0

//! Plant data model shared by the database layer and the UI.

/// Defines a fieldless enum that is stored in the database as a `snake_case` string and
/// deserialised from the built-in plant list with the same names.
macro_rules! vocabulary {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $key:literal, $label:literal;)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, serde::Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($variant,)+
        }

        #[allow(dead_code, reason = "not every vocabulary uses every helper yet")]
        impl $name {
            /// Every value, in display order.
            pub const ALL: &[Self] = &[$(Self::$variant,)+];

            /// The identifier stored in the database.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $key,)+
                }
            }

            /// Parses a value stored in the database.
            #[must_use]
            pub fn from_db(value: &str) -> Option<Self> {
                match value {
                    $($key => Some(Self::$variant),)+
                    _ => None,
                }
            }

            /// The localized name shown in the interface.
            #[must_use]
            pub fn label(self) -> String {
                match self {
                    $(Self::$variant => crate::fl!($label),)+
                }
            }
        }
    };
}

pub(crate) use vocabulary;

vocabulary! {
    /// The vertical layer a plant occupies in a food forest.
    Layer {
        Canopy => "canopy", "layer-canopy";
        SubCanopy => "sub_canopy", "layer-sub-canopy";
        Shrub => "shrub", "layer-shrub";
        Herbaceous => "herbaceous", "layer-herbaceous";
        Groundcover => "groundcover", "layer-groundcover";
        Vine => "vine", "layer-vine";
        Root => "root", "layer-root";
        Fungal => "fungal", "layer-fungal";
    }
}

vocabulary! {
    /// How long a plant lives.
    Lifecycle {
        Annual => "annual", "lifecycle-annual";
        Biennial => "biennial", "lifecycle-biennial";
        Perennial => "perennial", "lifecycle-perennial";
    }
}

vocabulary! {
    /// Light conditions a plant tolerates.
    Sun {
        Full => "full", "sun-full";
        Partial => "partial", "sun-partial";
        Shade => "shade", "sun-shade";
    }
}

vocabulary! {
    /// How much water a plant needs.
    Water {
        Low => "low", "water-low";
        Medium => "medium", "water-medium";
        High => "high", "water-high";
    }
}

vocabulary! {
    /// A role a plant plays in the system.
    Function {
        Food => "food", "function-food";
        Medicinal => "medicinal", "function-medicinal";
        NitrogenFixer => "nitrogen_fixer", "function-nitrogen-fixer";
        DynamicAccumulator => "dynamic_accumulator", "function-dynamic-accumulator";
        Pollinator => "pollinator", "function-pollinator";
        Insectary => "insectary", "function-insectary";
        Wildlife => "wildlife", "function-wildlife";
        ChopAndDrop => "chop_and_drop", "function-chop-and-drop";
        GroundCover => "ground_cover", "function-ground-cover";
        Windbreak => "windbreak", "function-windbreak";
        Hedge => "hedge", "function-hedge";
        ErosionControl => "erosion_control", "function-erosion-control";
        Wood => "wood", "function-wood";
    }
}

vocabulary! {
    /// A part of a plant that people can eat.
    EdiblePart {
        Fruit => "fruit", "part-fruit";
        Nut => "nut", "part-nut";
        Seed => "seed", "part-seed";
        Leaves => "leaves", "part-leaves";
        Flowers => "flowers", "part-flowers";
        Stems => "stems", "part-stems";
        Shoots => "shoots", "part-shoots";
        Roots => "roots", "part-roots";
        Sap => "sap", "part-sap";
        Mushroom => "mushroom", "part-mushroom";
    }
}

/// A plant as stored in the database.
#[derive(Clone, Debug, PartialEq)]
pub struct Plant {
    pub id: i64,
    pub common_name: String,
    pub scientific_name: String,
    pub family: String,
    pub layer: Layer,
    pub lifecycle: Lifecycle,
    /// USDA hardiness zone range; `None` for annuals and fungi.
    pub zones: Option<(u8, u8)>,
    pub height_m: Option<f32>,
    pub spread_m: Option<f32>,
    pub sun: Vec<Sun>,
    pub water: Option<Water>,
    pub functions: Vec<Function>,
    pub edible_parts: Vec<EdiblePart>,
    pub notes: String,
    /// Whether this plant came from the built-in plant list.
    pub builtin: bool,
    /// Whether an image is stored for this plant.
    pub has_image: bool,
    /// Whether this built-in plant has been hidden by the user.
    pub hidden: bool,
}

impl Plant {
    /// A new, empty user plant.
    #[must_use]
    pub fn new() -> Self {
        Self {
            id: 0,
            common_name: String::new(),
            scientific_name: String::new(),
            family: String::new(),
            layer: Layer::Herbaceous,
            lifecycle: Lifecycle::Perennial,
            zones: None,
            height_m: None,
            spread_m: None,
            sun: Vec::new(),
            water: None,
            functions: Vec::new(),
            edible_parts: Vec::new(),
            notes: String::new(),
            builtin: false,
            has_image: false,
            hidden: false,
        }
    }

    /// Whether the plant matches a case-insensitive search across its names and family.
    #[must_use]
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty()
            || [&self.common_name, &self.scientific_name, &self.family]
                .iter()
                .any(|field| field.to_lowercase().contains(&query))
    }
}
