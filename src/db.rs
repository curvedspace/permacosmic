// SPDX-License-Identifier: MPL-2.0

//! Local SQLite storage.
//!
//! The database lives in the user's data directory
//! (`~/.local/share/<APP_ID>/permacosmic.db`). The schema is upgraded with
//! migrations tracked by SQLite's `user_version`, and the built-in plant list from
//! `resources/plants.toml` is merged in whenever its version increases.

use crate::guild::{Guild, GuildMember};
use crate::homestead::{Area, AreaKind, Homestead, Planting, PlantingStatus};
use crate::journal::{EntryKind, JournalEntry, NewPhoto, PhotoId, YieldUnit};
use crate::plant::{EdiblePart, Function, Layer, Lifecycle, Plant, Sun, Water};
use crate::site_map::{self, Background, SiteMap};
use crate::tasks::{GardenTask, Recurrence, TaskCategory};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Schema migrations, applied in order. Never edit a migration that has shipped;
/// append a new one instead.
const MIGRATIONS: &[&str] = &[
    // 1: plants
    "
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );

    CREATE TABLE plants (
        id              INTEGER PRIMARY KEY,
        builtin_key     TEXT UNIQUE,
        common_name     TEXT NOT NULL,
        scientific_name TEXT NOT NULL DEFAULT '',
        family          TEXT NOT NULL DEFAULT '',
        layer           TEXT NOT NULL,
        lifecycle       TEXT NOT NULL,
        zone_min        INTEGER,
        zone_max        INTEGER,
        height_m        REAL,
        spread_m        REAL,
        sun_full        INTEGER NOT NULL DEFAULT 0,
        sun_partial     INTEGER NOT NULL DEFAULT 0,
        sun_shade       INTEGER NOT NULL DEFAULT 0,
        water           TEXT,
        notes           TEXT NOT NULL DEFAULT '',
        created_at      TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at      TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );

    CREATE TABLE plant_functions (
        plant_id INTEGER NOT NULL REFERENCES plants(id) ON DELETE CASCADE,
        function TEXT NOT NULL,
        PRIMARY KEY (plant_id, function)
    );

    CREATE TABLE plant_edible_parts (
        plant_id INTEGER NOT NULL REFERENCES plants(id) ON DELETE CASCADE,
        part     TEXT NOT NULL,
        PRIMARY KEY (plant_id, part)
    );
    ",
    // 2: hiding built-in plants, and plant images
    "
    ALTER TABLE plants ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;

    CREATE TABLE plant_images (
        plant_id INTEGER PRIMARY KEY REFERENCES plants(id) ON DELETE CASCADE,
        mime     TEXT NOT NULL,
        data     BLOB NOT NULL
    );
    ",
    // 3: guilds
    "
    CREATE TABLE guilds (
        id         INTEGER PRIMARY KEY,
        name       TEXT NOT NULL,
        notes      TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );

    CREATE TABLE guild_members (
        guild_id INTEGER NOT NULL REFERENCES guilds(id) ON DELETE CASCADE,
        plant_id INTEGER NOT NULL REFERENCES plants(id) ON DELETE CASCADE,
        quantity INTEGER NOT NULL DEFAULT 1,
        central  INTEGER NOT NULL DEFAULT 0,
        position INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (guild_id, plant_id)
    );

    CREATE UNIQUE INDEX guild_members_one_central ON guild_members (guild_id) WHERE central = 1;
    ",
    // 4: homestead areas and plantings
    "
    CREATE TABLE areas (
        id                INTEGER PRIMARY KEY,
        name              TEXT NOT NULL,
        kind              TEXT NOT NULL DEFAULT 'bed',
        permaculture_zone INTEGER,
        size_m2           REAL,
        sun               TEXT,
        notes             TEXT NOT NULL DEFAULT '',
        created_at        TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at        TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );

    CREATE TABLE plantings (
        id         INTEGER PRIMARY KEY,
        area_id    INTEGER NOT NULL REFERENCES areas(id) ON DELETE CASCADE,
        plant_id   INTEGER NOT NULL REFERENCES plants(id) ON DELETE RESTRICT,
        guild_id   INTEGER REFERENCES guilds(id) ON DELETE SET NULL,
        variety    TEXT NOT NULL DEFAULT '',
        quantity   INTEGER NOT NULL DEFAULT 1,
        status     TEXT NOT NULL DEFAULT 'planned',
        planted_on TEXT,
        notes      TEXT NOT NULL DEFAULT '',
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );

    CREATE INDEX plantings_area ON plantings (area_id);
    CREATE INDEX plantings_plant ON plantings (plant_id);
    ",
    // 5: tasks
    "
    CREATE TABLE tasks (
        id          INTEGER PRIMARY KEY,
        title       TEXT NOT NULL,
        category    TEXT NOT NULL DEFAULT 'other',
        notes       TEXT NOT NULL DEFAULT '',
        due_on      TEXT,
        done_on     TEXT,
        recurrence  TEXT NOT NULL DEFAULT 'never',
        area_id     INTEGER REFERENCES areas(id) ON DELETE SET NULL,
        planting_id INTEGER REFERENCES plantings(id) ON DELETE SET NULL,
        created_at  TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at  TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );

    CREATE INDEX tasks_due ON tasks (due_on);
    CREATE INDEX tasks_planting ON tasks (planting_id);
    ",
    // 6: journal
    "
    CREATE TABLE journal_entries (
        id          INTEGER PRIMARY KEY,
        entry_date  TEXT NOT NULL,
        kind        TEXT NOT NULL DEFAULT 'observation',
        body        TEXT NOT NULL DEFAULT '',
        area_id     INTEGER REFERENCES areas(id) ON DELETE SET NULL,
        planting_id INTEGER REFERENCES plantings(id) ON DELETE SET NULL,
        plant_id    INTEGER REFERENCES plants(id) ON DELETE SET NULL,
        amount      REAL,
        unit        TEXT NOT NULL DEFAULT 'kg',
        created_at  TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        updated_at  TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );

    CREATE INDEX journal_date ON journal_entries (entry_date);
    CREATE INDEX journal_planting ON journal_entries (planting_id);
    CREATE INDEX journal_plant ON journal_entries (plant_id);

    CREATE TABLE journal_photos (
        id        INTEGER PRIMARY KEY,
        entry_id  INTEGER NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE,
        position  INTEGER NOT NULL,
        thumbnail BLOB NOT NULL,
        data      BLOB NOT NULL
    );

    CREATE INDEX journal_photos_entry ON journal_photos (entry_id, position);
    ",
    // 7: site map
    "
    CREATE TABLE area_outlines (
        area_id INTEGER PRIMARY KEY REFERENCES areas(id) ON DELETE CASCADE,
        points  TEXT NOT NULL
    );

    CREATE TABLE planting_positions (
        planting_id INTEGER PRIMARY KEY REFERENCES plantings(id) ON DELETE CASCADE,
        x           REAL NOT NULL,
        y           REAL NOT NULL
    );

    CREATE TABLE site_map_background (
        id        INTEGER PRIMARY KEY CHECK (id = 1),
        image     BLOB NOT NULL,
        width_px  INTEGER NOT NULL,
        height_px INTEGER NOT NULL,
        width_m   REAL NOT NULL
    );
    ",
];

/// `meta` key holding the site's USDA hardiness zone.
const HARDINESS_ZONE_KEY: &str = "hardiness_zone";

/// An example guild: name, notes and members as (built-in plant key, quantity). The
/// first member is the central plant.
type ExampleGuild = (&'static str, &'static str, &'static [(&'static str, u32)]);

/// Example guilds added to a new database.
const EXAMPLE_GUILDS: &[ExampleGuild] = &[
    (
        "Apple guild",
        "A classic fruit tree guild. Comfrey is cut for mulch under the canopy, chives and \
         nasturtium edge the root zone, yarrow and clover feed pollinators and beneficial \
         insects, and the pea shrub fixes nitrogen.",
        &[
            ("malus-domestica", 1),
            ("caragana-arborescens", 1),
            ("symphytum-x-uplandicum", 4),
            ("allium-schoenoprasum", 6),
            ("achillea-millefolium", 3),
            ("tropaeolum-majus", 3),
            ("trifolium-repens", 1),
        ],
    ),
    (
        "Three Sisters",
        "The traditional Indigenous North American polyculture. Maize gives the beans a pole \
         to climb, beans fix nitrogen, and squash shades out weeds and holds soil moisture.",
        &[
            ("zea-mays", 9),
            ("phaseolus-vulgaris", 9),
            ("cucurbita-maxima", 2),
        ],
    ),
];

/// `meta` key recording that the example guilds have been added.
const EXAMPLE_GUILDS_KEY: &str = "example_guilds_added";

/// The built-in plant list, embedded at compile time.
const BUILTIN_PLANTS: &str = include_str!("../resources/plants.toml");

/// `meta` key recording which version of the built-in plant list has been merged.
const BUILTIN_PLANTS_VERSION_KEY: &str = "builtin_plants_version";

/// Errors from opening or querying the database.
#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    BuiltinPlants(toml::de::Error),
    NoDataDir,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(why) => write!(f, "{why}"),
            Self::Sqlite(why) => write!(f, "database error: {why}"),
            Self::BuiltinPlants(why) => write!(f, "invalid built-in plant list: {why}"),
            Self::NoDataDir => write!(f, "could not determine the user data directory"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(why: std::io::Error) -> Self {
        Self::Io(why)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(why: rusqlite::Error) -> Self {
        Self::Sqlite(why)
    }
}

impl From<toml::de::Error> for Error {
    fn from(why: toml::de::Error) -> Self {
        Self::BuiltinPlants(why)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A cheaply cloneable handle to the database.
///
/// Calls block on SQLite, so run them off the UI thread, e.g. with
/// [`tokio::task::spawn_blocking`].
#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl fmt::Debug for Database {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}

impl Database {
    /// The default database location in the user's data directory.
    pub fn default_path(app_id: &str) -> Result<PathBuf> {
        let dir = dirs::data_dir().ok_or(Error::NoDataDir)?.join(app_id);
        Ok(dir.join("permacosmic.db"))
    }

    /// Opens (creating if needed) the database at `path` and brings it up to date.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    /// Opens a fresh in-memory database, for tests.
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        migrate(&mut conn)?;
        merge_builtin_plants(&mut conn)?;
        add_example_guilds(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        // A panic while holding the lock leaves SQLite itself consistent, so recover.
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Every visible plant, ordered by common name.
    pub fn plants(&self) -> Result<Vec<Plant>> {
        self.query_plants(false)
    }

    /// Every plant including hidden built-in ones, ordered by common name.
    pub fn all_plants(&self) -> Result<Vec<Plant>> {
        self.query_plants(true)
    }

    fn query_plants(&self, include_hidden: bool) -> Result<Vec<Plant>> {
        let conn = self.conn();

        let mut functions: HashMap<i64, Vec<Function>> = HashMap::new();
        let mut stmt = conn.prepare("SELECT plant_id, function FROM plant_functions")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(function) = Function::from_db(&row.get::<_, String>(1)?) {
                functions.entry(row.get(0)?).or_default().push(function);
            }
        }

        let mut parts: HashMap<i64, Vec<EdiblePart>> = HashMap::new();
        let mut stmt = conn.prepare("SELECT plant_id, part FROM plant_edible_parts")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(part) = EdiblePart::from_db(&row.get::<_, String>(1)?) {
                parts.entry(row.get(0)?).or_default().push(part);
            }
        }

        let mut stmt = conn.prepare(
            "SELECT id, common_name, scientific_name, family, layer, lifecycle,
                    zone_min, zone_max, height_m, spread_m,
                    sun_full, sun_partial, sun_shade, water, notes, builtin_key,
                    EXISTS (SELECT 1 FROM plant_images WHERE plant_id = plants.id),
                    hidden
             FROM plants
             WHERE hidden = 0 OR ?1
             ORDER BY common_name COLLATE NOCASE",
        )?;
        let plants = stmt
            .query_map([include_hidden], |row| {
                let id: i64 = row.get(0)?;
                let sun = [(10, Sun::Full), (11, Sun::Partial), (12, Sun::Shade)]
                    .into_iter()
                    .filter_map(|(col, sun)| match row.get::<_, bool>(col) {
                        Ok(true) => Some(Ok(sun)),
                        Ok(false) => None,
                        Err(why) => Some(Err(why)),
                    })
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let zone_min: Option<u8> = row.get(6)?;
                let zone_max: Option<u8> = row.get(7)?;

                let mut functions = functions.remove(&id).unwrap_or_default();
                functions.sort();
                let mut edible_parts = parts.remove(&id).unwrap_or_default();
                edible_parts.sort();

                Ok(Plant {
                    id,
                    common_name: row.get(1)?,
                    scientific_name: row.get(2)?,
                    family: row.get(3)?,
                    layer: Layer::from_db(&row.get::<_, String>(4)?).unwrap_or(Layer::Herbaceous),
                    lifecycle: Lifecycle::from_db(&row.get::<_, String>(5)?)
                        .unwrap_or(Lifecycle::Perennial),
                    zones: zone_min.zip(zone_max),
                    height_m: row.get(8)?,
                    spread_m: row.get(9)?,
                    sun,
                    water: row
                        .get::<_, Option<String>>(13)?
                        .as_deref()
                        .and_then(Water::from_db),
                    functions,
                    edible_parts,
                    notes: row.get(14)?,
                    builtin: row.get::<_, Option<String>>(15)?.is_some(),
                    has_image: row.get(16)?,
                    hidden: row.get(17)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(plants)
    }

    /// Adds a plant and returns its id. The plant's `id`, `builtin` and `has_image`
    /// fields are ignored.
    pub fn insert_plant(&self, plant: &Plant) -> Result<i64> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO plants (
                common_name, scientific_name, family, layer, lifecycle,
                zone_min, zone_max, height_m, spread_m,
                sun_full, sun_partial, sun_shade, water, notes
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                plant.common_name,
                plant.scientific_name,
                plant.family,
                plant.layer.as_str(),
                plant.lifecycle.as_str(),
                plant.zones.map(|(min, _)| min),
                plant.zones.map(|(_, max)| max),
                plant.height_m,
                plant.spread_m,
                plant.sun.contains(&Sun::Full),
                plant.sun.contains(&Sun::Partial),
                plant.sun.contains(&Sun::Shade),
                plant.water.map(Water::as_str),
                plant.notes,
            ],
        )?;
        let id = tx.last_insert_rowid();
        write_tags(&tx, id, &plant.functions, &plant.edible_parts)?;
        tx.commit()?;
        Ok(id)
    }

    /// Saves changes to an existing plant. The plant's `builtin` and `has_image`
    /// fields are ignored.
    pub fn update_plant(&self, plant: &Plant) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let updated = tx.execute(
            "UPDATE plants SET
                common_name = ?2, scientific_name = ?3, family = ?4, layer = ?5,
                lifecycle = ?6, zone_min = ?7, zone_max = ?8, height_m = ?9, spread_m = ?10,
                sun_full = ?11, sun_partial = ?12, sun_shade = ?13, water = ?14, notes = ?15,
                updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            params![
                plant.id,
                plant.common_name,
                plant.scientific_name,
                plant.family,
                plant.layer.as_str(),
                plant.lifecycle.as_str(),
                plant.zones.map(|(min, _)| min),
                plant.zones.map(|(_, max)| max),
                plant.height_m,
                plant.spread_m,
                plant.sun.contains(&Sun::Full),
                plant.sun.contains(&Sun::Partial),
                plant.sun.contains(&Sun::Shade),
                plant.water.map(Water::as_str),
                plant.notes,
            ],
        )?;
        if updated == 0 {
            return Err(Error::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        }
        tx.execute(
            "DELETE FROM plant_functions WHERE plant_id = ?1",
            [plant.id],
        )?;
        tx.execute(
            "DELETE FROM plant_edible_parts WHERE plant_id = ?1",
            [plant.id],
        )?;
        write_tags(&tx, plant.id, &plant.functions, &plant.edible_parts)?;
        tx.commit()?;
        Ok(())
    }

    /// Removes a plant. Built-in plants, and plants recorded in the homestead or the
    /// journal, are hidden instead of deleted: built-in ones so that merging a newer built-in plant
    /// list doesn't bring them back, and recorded ones to keep the homestead's history.
    pub fn delete_plant(&self, id: i64) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE plants SET hidden = 1, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1
               AND (builtin_key IS NOT NULL
                    OR EXISTS (SELECT 1 FROM plantings WHERE plant_id = ?1)
                    OR EXISTS (SELECT 1 FROM journal_entries WHERE plant_id = ?1))",
            [id],
        )?;
        tx.execute("DELETE FROM plants WHERE id = ?1 AND hidden = 0", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Shows all hidden built-in plants again and returns how many there were.
    pub fn restore_hidden_plants(&self) -> Result<usize> {
        Ok(self
            .conn()
            .execute("UPDATE plants SET hidden = 0 WHERE hidden = 1", [])?)
    }

    /// The plant's image, as encoded bytes.
    pub fn plant_image(&self, id: i64) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT data FROM plant_images WHERE plant_id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The homestead's settings, areas and plantings.
    pub fn homestead(&self) -> Result<Homestead> {
        let conn = self.conn();

        let hardiness_zone = conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [HARDINESS_ZONE_KEY],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .and_then(|value| value.parse().ok());

        let mut stmt = conn.prepare(
            "SELECT id, name, kind, permaculture_zone, size_m2, sun, notes FROM areas
             ORDER BY permaculture_zone IS NULL, permaculture_zone, name COLLATE NOCASE",
        )?;
        let areas = stmt
            .query_map([], |row| {
                Ok(Area {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    kind: AreaKind::from_db(&row.get::<_, String>(2)?).unwrap_or(AreaKind::Other),
                    permaculture_zone: row.get(3)?,
                    size_m2: row.get(4)?,
                    sun: row
                        .get::<_, Option<String>>(5)?
                        .as_deref()
                        .and_then(Sun::from_db),
                    notes: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut stmt = conn.prepare(
            "SELECT id, area_id, plant_id, guild_id, variety, quantity, status, planted_on, notes
             FROM plantings
             ORDER BY planted_on IS NULL, planted_on, id",
        )?;
        let plantings = stmt
            .query_map([], |row| {
                Ok(Planting {
                    id: row.get(0)?,
                    area_id: row.get(1)?,
                    plant_id: row.get(2)?,
                    guild_id: row.get(3)?,
                    variety: row.get(4)?,
                    quantity: row.get(5)?,
                    status: PlantingStatus::from_db(&row.get::<_, String>(6)?)
                        .unwrap_or(PlantingStatus::Growing),
                    planted_on: row
                        .get::<_, Option<String>>(7)?
                        .and_then(|date| date.parse().ok()),
                    notes: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(Homestead {
            hardiness_zone,
            areas,
            plantings,
        })
    }

    /// Sets or clears the site's USDA hardiness zone.
    pub fn set_hardiness_zone(&self, zone: Option<u8>) -> Result<()> {
        let conn = self.conn();
        match zone {
            Some(zone) => conn.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![HARDINESS_ZONE_KEY, zone.to_string()],
            )?,
            None => conn.execute("DELETE FROM meta WHERE key = ?1", [HARDINESS_ZONE_KEY])?,
        };
        Ok(())
    }

    /// Adds an area and returns its id.
    pub fn insert_area(&self, area: &Area) -> Result<i64> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO areas (name, kind, permaculture_zone, size_m2, sun, notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                area.name,
                area.kind.as_str(),
                area.permaculture_zone,
                area.size_m2,
                area.sun.map(Sun::as_str),
                area.notes,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn update_area(&self, area: &Area) -> Result<()> {
        let updated = self.conn().execute(
            "UPDATE areas SET name = ?2, kind = ?3, permaculture_zone = ?4, size_m2 = ?5,
                sun = ?6, notes = ?7, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            params![
                area.id,
                area.name,
                area.kind.as_str(),
                area.permaculture_zone,
                area.size_m2,
                area.sun.map(Sun::as_str),
                area.notes,
            ],
        )?;
        if updated == 0 {
            return Err(Error::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        }
        Ok(())
    }

    /// Deletes an area and everything planted in it.
    pub fn delete_area(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM areas WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Adds plantings in one transaction and returns their ids.
    pub fn insert_plantings(&self, plantings: &[Planting]) -> Result<Vec<i64>> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut ids = Vec::with_capacity(plantings.len());
        for planting in plantings {
            tx.execute(
                "INSERT INTO plantings
                    (area_id, plant_id, guild_id, variety, quantity, status, planted_on, notes)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    planting.area_id,
                    planting.plant_id,
                    planting.guild_id,
                    planting.variety,
                    planting.quantity,
                    planting.status.as_str(),
                    planting.planted_on.map(|date| date.to_string()),
                    planting.notes,
                ],
            )?;
            ids.push(tx.last_insert_rowid());
        }
        tx.commit()?;
        Ok(ids)
    }

    pub fn update_planting(&self, planting: &Planting) -> Result<()> {
        let updated = self.conn().execute(
            "UPDATE plantings SET area_id = ?2, plant_id = ?3, guild_id = ?4, variety = ?5,
                quantity = ?6, status = ?7, planted_on = ?8, notes = ?9,
                updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            params![
                planting.id,
                planting.area_id,
                planting.plant_id,
                planting.guild_id,
                planting.variety,
                planting.quantity,
                planting.status.as_str(),
                planting.planted_on.map(|date| date.to_string()),
                planting.notes,
            ],
        )?;
        if updated == 0 {
            return Err(Error::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        }
        Ok(())
    }

    pub fn delete_planting(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM plantings WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Every task, ordered by due date (undated last).
    pub fn tasks(&self) -> Result<Vec<GardenTask>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, title, category, notes, due_on, done_on, recurrence, area_id, planting_id
             FROM tasks
             ORDER BY due_on IS NULL, due_on, id",
        )?;
        let date = |value: Option<String>| value.and_then(|date| date.parse().ok());
        let tasks = stmt
            .query_map([], |row| {
                Ok(GardenTask {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    category: TaskCategory::from_db(&row.get::<_, String>(2)?)
                        .unwrap_or(TaskCategory::Other),
                    notes: row.get(3)?,
                    due_on: date(row.get(4)?),
                    done_on: date(row.get(5)?),
                    recurrence: Recurrence::from_db(&row.get::<_, String>(6)?)
                        .unwrap_or(Recurrence::Never),
                    area_id: row.get(7)?,
                    planting_id: row.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(tasks)
    }

    /// Adds a task and returns its id.
    pub fn insert_task(&self, task: &GardenTask) -> Result<i64> {
        let conn = self.conn();
        insert_task(&conn, task)
    }

    pub fn update_task(&self, task: &GardenTask) -> Result<()> {
        let updated = self.conn().execute(
            "UPDATE tasks SET title = ?2, category = ?3, notes = ?4, due_on = ?5, done_on = ?6,
                recurrence = ?7, area_id = ?8, planting_id = ?9, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            params![
                task.id,
                task.title,
                task.category.as_str(),
                task.notes,
                task.due_on.map(|date| date.to_string()),
                task.done_on.map(|date| date.to_string()),
                task.recurrence.as_str(),
                task.area_id,
                task.planting_id,
            ],
        )?;
        if updated == 0 {
            return Err(Error::Sqlite(rusqlite::Error::QueryReturnedNoRows));
        }
        Ok(())
    }

    pub fn delete_task(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM tasks WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Marks a task done on `date`, or not done when `date` is `None`.
    ///
    /// Completing a repeating task schedules its next occurrence, and completing a
    /// planting task marks a planned planting as growing from that date.
    pub fn set_task_done(&self, id: i64, date: Option<jiff::civil::Date>) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE tasks SET done_on = ?2, updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
            params![id, date.map(|date| date.to_string())],
        )?;

        if let Some(done_on) = date {
            let task = tx.query_row(
                "SELECT title, category, notes, due_on, recurrence, area_id, planting_id
                 FROM tasks WHERE id = ?1",
                [id],
                |row| {
                    Ok(GardenTask {
                        id,
                        title: row.get(0)?,
                        category: TaskCategory::from_db(&row.get::<_, String>(1)?)
                            .unwrap_or(TaskCategory::Other),
                        notes: row.get(2)?,
                        due_on: row
                            .get::<_, Option<String>>(3)?
                            .and_then(|date| date.parse().ok()),
                        done_on: Some(done_on),
                        recurrence: Recurrence::from_db(&row.get::<_, String>(4)?)
                            .unwrap_or(Recurrence::Never),
                        area_id: row.get(5)?,
                        planting_id: row.get(6)?,
                    })
                },
            )?;

            if let Some(next) = task.next_occurrence(done_on) {
                insert_task(&tx, &next)?;
            }

            if task.category == TaskCategory::Plant
                && let Some(planting_id) = task.planting_id
            {
                tx.execute(
                    "UPDATE plantings
                     SET status = 'growing', planted_on = COALESCE(planted_on, ?2),
                         updated_at = CURRENT_TIMESTAMP
                     WHERE id = ?1 AND status = 'planned'",
                    params![planting_id, done_on.to_string()],
                )?;
            }
        }

        tx.commit()?;
        Ok(())
    }

    /// Every journal entry, newest first, with the ids of its photos.
    pub fn journal(&self) -> Result<Vec<JournalEntry>> {
        let conn = self.conn();

        let mut photos: HashMap<i64, Vec<PhotoId>> = HashMap::new();
        let mut stmt =
            conn.prepare("SELECT entry_id, id FROM journal_photos ORDER BY entry_id, position")?;
        for row in stmt.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)))? {
            let (entry_id, photo_id) = row?;
            photos.entry(entry_id).or_default().push(photo_id);
        }

        let mut stmt = conn.prepare(
            "SELECT id, entry_date, kind, body, area_id, planting_id, plant_id, amount, unit
             FROM journal_entries
             ORDER BY entry_date DESC, id DESC",
        )?;
        let entries = stmt
            .query_map([], |row| {
                let id: i64 = row.get(0)?;
                let Ok(date) = row.get::<_, String>(1)?.parse() else {
                    return Ok(None);
                };
                Ok(Some(JournalEntry {
                    id,
                    date,
                    kind: EntryKind::from_db(&row.get::<_, String>(2)?).unwrap_or(EntryKind::Note),
                    text: row.get(3)?,
                    area_id: row.get(4)?,
                    planting_id: row.get(5)?,
                    plant_id: row.get(6)?,
                    amount: row.get(7)?,
                    unit: YieldUnit::from_db(&row.get::<_, String>(8)?)
                        .unwrap_or(YieldUnit::Kilograms),
                    photos: Vec::new(),
                }))
            })?
            .filter_map(std::result::Result::transpose)
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(|mut entry| {
                entry.photos = photos.remove(&entry.id).unwrap_or_default();
                entry
            })
            .collect();
        Ok(entries)
    }

    /// The thumbnails of the given photos.
    pub fn journal_thumbnails(&self, ids: &[PhotoId]) -> Result<Vec<(PhotoId, Vec<u8>)>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT thumbnail FROM journal_photos WHERE id = ?1")?;
        let mut thumbnails = Vec::with_capacity(ids.len());
        for &id in ids {
            if let Some(data) = stmt.query_row([id], |row| row.get(0)).optional()? {
                thumbnails.push((id, data));
            }
        }
        Ok(thumbnails)
    }

    /// A journal photo at full size.
    pub fn journal_photo(&self, id: PhotoId) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT data FROM journal_photos WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Adds or updates a journal entry and returns its id.
    ///
    /// The entry's `photos` lists the existing photos to keep, in order; others are
    /// removed. `new_photos` are added after them.
    pub fn save_journal_entry(&self, entry: &JournalEntry, new_photos: &[NewPhoto]) -> Result<i64> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let date = entry.date.to_string();
        let id = if entry.id == 0 {
            tx.execute(
                "INSERT INTO journal_entries
                    (entry_date, kind, body, area_id, planting_id, plant_id, amount, unit)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    date,
                    entry.kind.as_str(),
                    entry.text,
                    entry.area_id,
                    entry.planting_id,
                    entry.plant_id,
                    entry.amount,
                    entry.unit.as_str(),
                ],
            )?;
            tx.last_insert_rowid()
        } else {
            let updated = tx.execute(
                "UPDATE journal_entries
                 SET entry_date = ?1, kind = ?2, body = ?3, area_id = ?4, planting_id = ?5,
                     plant_id = ?6, amount = ?7, unit = ?8, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?9",
                params![
                    date,
                    entry.kind.as_str(),
                    entry.text,
                    entry.area_id,
                    entry.planting_id,
                    entry.plant_id,
                    entry.amount,
                    entry.unit.as_str(),
                    entry.id,
                ],
            )?;
            if updated == 0 {
                return Err(Error::Sqlite(rusqlite::Error::QueryReturnedNoRows));
            }
            entry.id
        };

        let existing: Vec<PhotoId> = tx
            .prepare("SELECT id FROM journal_photos WHERE entry_id = ?1")?
            .query_map([id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for photo in existing.iter().filter(|p| !entry.photos.contains(p)) {
            tx.execute("DELETE FROM journal_photos WHERE id = ?1", [photo])?;
        }
        for (position, photo) in (0_i64..).zip(&entry.photos) {
            tx.execute(
                "UPDATE journal_photos SET position = ?3 WHERE id = ?1 AND entry_id = ?2",
                params![photo, id, position],
            )?;
        }
        let kept = i64::try_from(entry.photos.len()).unwrap_or(i64::MAX);
        for (position, photo) in (kept..).zip(new_photos) {
            tx.execute(
                "INSERT INTO journal_photos (entry_id, position, thumbnail, data)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, position, photo.thumbnail, photo.data],
            )?;
        }

        tx.commit()?;
        Ok(id)
    }

    /// Removes a journal entry and its photos.
    pub fn delete_journal_entry(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM journal_entries WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Area outlines, planting positions and the background's size.
    pub fn site_map(&self) -> Result<SiteMap> {
        let conn = self.conn();
        let mut map = SiteMap::default();

        let mut stmt = conn.prepare("SELECT area_id, points FROM area_outlines")?;
        for row in stmt.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))? {
            let (area_id, points) = row?;
            let points = site_map::decode_points(&points);
            if points.len() >= 3 {
                map.outlines.insert(area_id, points);
            }
        }

        let mut stmt = conn.prepare("SELECT planting_id, x, y FROM planting_positions")?;
        for row in stmt.query_map([], |row| {
            Ok((row.get(0)?, site_map::Point::new(row.get(1)?, row.get(2)?)))
        })? {
            let (planting_id, point) = row?;
            map.positions.insert(planting_id, point);
        }

        map.background = conn
            .query_row(
                "SELECT width_m, width_px, height_px FROM site_map_background WHERE id = 1",
                [],
                |row| {
                    Ok(Background {
                        width_m: row.get(0)?,
                        width_px: row.get(1)?,
                        height_px: row.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(map)
    }

    /// Sets or, with `None`, removes an area's outline.
    pub fn set_area_outline(&self, area_id: i64, points: Option<&[site_map::Point]>) -> Result<()> {
        let conn = self.conn();
        match points {
            Some(points) => conn.execute(
                "INSERT INTO area_outlines (area_id, points) VALUES (?1, ?2)
                 ON CONFLICT (area_id) DO UPDATE SET points = excluded.points",
                params![area_id, site_map::encode_points(points)],
            )?,
            None => conn.execute("DELETE FROM area_outlines WHERE area_id = ?1", [area_id])?,
        };
        Ok(())
    }

    /// Places or, with `None`, removes a planting on the map.
    pub fn set_planting_position(
        &self,
        planting_id: i64,
        point: Option<site_map::Point>,
    ) -> Result<()> {
        let conn = self.conn();
        match point {
            Some(point) => conn.execute(
                "INSERT INTO planting_positions (planting_id, x, y) VALUES (?1, ?2, ?3)
                 ON CONFLICT (planting_id) DO UPDATE SET x = excluded.x, y = excluded.y",
                params![planting_id, point.x, point.y],
            )?,
            None => conn.execute(
                "DELETE FROM planting_positions WHERE planting_id = ?1",
                [planting_id],
            )?,
        };
        Ok(())
    }

    /// The site map's background picture, as JPEG.
    pub fn site_map_image(&self) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT image FROM site_map_background WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Sets the background picture, `width_m` metres wide, or removes it with `None`.
    pub fn set_site_map_image(&self, image: Option<(&[u8], Background)>) -> Result<()> {
        let conn = self.conn();
        match image {
            Some((data, background)) => conn.execute(
                "INSERT INTO site_map_background (id, image, width_px, height_px, width_m)
                 VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT (id) DO UPDATE SET image = excluded.image,
                    width_px = excluded.width_px, height_px = excluded.height_px,
                    width_m = excluded.width_m",
                params![
                    data,
                    background.width_px,
                    background.height_px,
                    background.width_m
                ],
            )?,
            None => conn.execute("DELETE FROM site_map_background", [])?,
        };
        Ok(())
    }

    /// Changes how wide the background picture is on the ground.
    pub fn set_site_map_width(&self, width_m: f32) -> Result<()> {
        self.conn().execute(
            "UPDATE site_map_background SET width_m = ?1 WHERE id = 1",
            [width_m],
        )?;
        Ok(())
    }

    /// Every guild with its members, ordered by name.
    pub fn guilds(&self) -> Result<Vec<Guild>> {
        let conn = self.conn();

        let mut members: HashMap<i64, Vec<GuildMember>> = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT guild_id, plant_id, quantity, central FROM guild_members
             ORDER BY guild_id, position",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            members.entry(row.get(0)?).or_default().push(GuildMember {
                plant_id: row.get(1)?,
                quantity: row.get(2)?,
                central: row.get(3)?,
            });
        }

        let mut stmt =
            conn.prepare("SELECT id, name, notes FROM guilds ORDER BY name COLLATE NOCASE")?;
        let guilds = stmt
            .query_map([], |row| {
                let id = row.get(0)?;
                Ok(Guild {
                    id,
                    name: row.get(1)?,
                    notes: row.get(2)?,
                    members: members.remove(&id).unwrap_or_default(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(guilds)
    }

    /// Creates an empty guild and returns its id.
    pub fn insert_guild(&self, name: &str) -> Result<i64> {
        let conn = self.conn();
        conn.execute("INSERT INTO guilds (name) VALUES (?1)", [name])?;
        Ok(conn.last_insert_rowid())
    }

    /// Saves a guild's name, notes and members, replacing what was stored.
    pub fn save_guild(&self, guild: &Guild) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        write_guild(&tx, guild)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_guild(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM guilds WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Replaces the plant's image with a JPEG, or removes it when `jpeg` is `None`.
    pub fn set_plant_image(&self, id: i64, jpeg: Option<&[u8]>) -> Result<()> {
        let conn = self.conn();
        match jpeg {
            Some(data) => conn.execute(
                "INSERT INTO plant_images (plant_id, mime, data) VALUES (?1, 'image/jpeg', ?2)
                 ON CONFLICT (plant_id) DO UPDATE SET mime = excluded.mime, data = excluded.data",
                params![id, data],
            )?,
            None => conn.execute("DELETE FROM plant_images WHERE plant_id = ?1", [id])?,
        };
        Ok(())
    }
}

fn insert_task(conn: &Connection, task: &GardenTask) -> Result<i64> {
    conn.execute(
        "INSERT INTO tasks
            (title, category, notes, due_on, done_on, recurrence, area_id, planting_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            task.title,
            task.category.as_str(),
            task.notes,
            task.due_on.map(|date| date.to_string()),
            task.done_on.map(|date| date.to_string()),
            task.recurrence.as_str(),
            task.area_id,
            task.planting_id,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn write_guild(tx: &Transaction<'_>, guild: &Guild) -> Result<()> {
    let updated = tx.execute(
        "UPDATE guilds SET name = ?2, notes = ?3, updated_at = CURRENT_TIMESTAMP WHERE id = ?1",
        params![guild.id, guild.name, guild.notes],
    )?;
    if updated == 0 {
        return Err(Error::Sqlite(rusqlite::Error::QueryReturnedNoRows));
    }
    tx.execute("DELETE FROM guild_members WHERE guild_id = ?1", [guild.id])?;
    for (position, member) in guild.members.iter().enumerate() {
        tx.execute(
            "INSERT INTO guild_members (guild_id, plant_id, quantity, central, position)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                guild.id,
                member.plant_id,
                member.quantity,
                member.central,
                i64::try_from(position).unwrap_or(i64::MAX)
            ],
        )?;
    }
    Ok(())
}

/// Adds the example guilds once, the first time the database has guild support.
fn add_example_guilds(conn: &mut Connection) -> Result<()> {
    let added: bool = conn
        .query_row(
            "SELECT 1 FROM meta WHERE key = ?1",
            [EXAMPLE_GUILDS_KEY],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if added {
        return Ok(());
    }

    let tx = conn.transaction()?;
    for (name, notes, members) in EXAMPLE_GUILDS {
        tx.execute(
            "INSERT INTO guilds (name, notes) VALUES (?1, ?2)",
            params![name, notes],
        )?;
        let mut guild = Guild {
            id: tx.last_insert_rowid(),
            name: (*name).to_string(),
            notes: (*notes).to_string(),
            members: Vec::new(),
        };
        for &(key, quantity) in *members {
            let plant_id: Option<i64> = tx
                .query_row(
                    "SELECT id FROM plants WHERE builtin_key = ?1",
                    [key],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(plant_id) = plant_id {
                guild.add(plant_id);
                guild.set_quantity(plant_id, quantity);
            }
        }
        write_guild(&tx, &guild)?;
    }
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, '1')",
        [EXAMPLE_GUILDS_KEY],
    )?;
    tx.commit()?;
    Ok(())
}

/// Stores a plant's functions and edible parts.
fn write_tags(
    tx: &Transaction<'_>,
    id: i64,
    functions: &[Function],
    edible_parts: &[EdiblePart],
) -> Result<()> {
    for function in functions {
        tx.execute(
            "INSERT OR IGNORE INTO plant_functions (plant_id, function) VALUES (?1, ?2)",
            params![id, function.as_str()],
        )?;
    }
    for part in edible_parts {
        tx.execute(
            "INSERT OR IGNORE INTO plant_edible_parts (plant_id, part) VALUES (?1, ?2)",
            params![id, part.as_str()],
        )?;
    }
    Ok(())
}

/// Applies any migrations newer than the database's `user_version`.
fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (version, sql) in (1_i64..).zip(MIGRATIONS).skip_while(|(v, _)| *v <= current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct BuiltinPlants {
    version: u32,
    plant: Vec<BuiltinPlant>,
}

#[derive(Deserialize)]
struct BuiltinPlant {
    key: String,
    common_name: String,
    scientific_name: String,
    family: String,
    layer: Layer,
    lifecycle: Lifecycle,
    zones: Option<(u8, u8)>,
    height_m: Option<f32>,
    spread_m: Option<f32>,
    #[serde(default)]
    sun: Vec<Sun>,
    water: Option<Water>,
    #[serde(default)]
    functions: Vec<Function>,
    #[serde(default)]
    edible_parts: Vec<EdiblePart>,
    #[serde(default)]
    notes: String,
}

fn parse_builtin_plants() -> Result<BuiltinPlants> {
    Ok(toml::from_str(BUILTIN_PLANTS)?)
}

/// Inserts built-in plants that the database doesn't have yet. Plants already present
/// (matched by key) are left alone so the user's edits are preserved.
fn merge_builtin_plants(conn: &mut Connection) -> Result<()> {
    let builtin = parse_builtin_plants()?;

    let merged: Option<u32> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [BUILTIN_PLANTS_VERSION_KEY],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .and_then(|value| value.parse().ok());
    if merged.is_some_and(|merged| merged >= builtin.version) {
        return Ok(());
    }

    let tx = conn.transaction()?;
    for plant in &builtin.plant {
        insert_builtin_plant(&tx, plant)?;
    }
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        params![BUILTIN_PLANTS_VERSION_KEY, builtin.version.to_string()],
    )?;
    tx.commit()?;
    Ok(())
}

fn insert_builtin_plant(tx: &Transaction<'_>, plant: &BuiltinPlant) -> Result<()> {
    let inserted = tx.execute(
        "INSERT OR IGNORE INTO plants (
            builtin_key, common_name, scientific_name, family, layer, lifecycle,
            zone_min, zone_max, height_m, spread_m,
            sun_full, sun_partial, sun_shade, water, notes
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            plant.key,
            plant.common_name,
            plant.scientific_name,
            plant.family,
            plant.layer.as_str(),
            plant.lifecycle.as_str(),
            plant.zones.map(|(min, _)| min),
            plant.zones.map(|(_, max)| max),
            plant.height_m,
            plant.spread_m,
            plant.sun.contains(&Sun::Full),
            plant.sun.contains(&Sun::Partial),
            plant.sun.contains(&Sun::Shade),
            plant.water.map(Water::as_str),
            plant.notes,
        ],
    )?;
    if inserted == 0 {
        return Ok(());
    }

    write_tags(
        tx,
        tx.last_insert_rowid(),
        &plant.functions,
        &plant.edible_parts,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn builtin_plant_list_is_valid() {
        let builtin = parse_builtin_plants().expect("plants.toml should parse");
        assert!(!builtin.plant.is_empty());

        let mut keys = HashSet::new();
        for plant in &builtin.plant {
            assert!(keys.insert(&plant.key), "duplicate key {}", plant.key);
            assert!(
                !plant.common_name.is_empty(),
                "{} has no common name",
                plant.key
            );
            assert!(!plant.sun.is_empty(), "{} has no sun tolerance", plant.key);
            if let Some((min, max)) = plant.zones {
                assert!(min <= max && max <= 13, "{} has bad zones", plant.key);
            }
            if plant.lifecycle == Lifecycle::Annual {
                assert!(plant.zones.is_none(), "annual {} has zones", plant.key);
            }
        }
    }

    #[test]
    fn new_database_contains_builtin_plants() {
        let db = Database::open_in_memory().unwrap();
        let plants = db.plants().unwrap();
        let builtin = parse_builtin_plants().unwrap();
        assert_eq!(plants.len(), builtin.plant.len());

        let comfrey = plants
            .iter()
            .find(|plant| plant.scientific_name == "Symphytum × uplandicum")
            .unwrap();
        assert_eq!(comfrey.layer, Layer::Herbaceous);
        assert_eq!(comfrey.zones, Some((4, 9)));
        assert!(comfrey.functions.contains(&Function::DynamicAccumulator));
        assert!(comfrey.edible_parts.is_empty());
        assert!(comfrey.builtin);
    }

    #[test]
    fn merging_twice_does_not_duplicate_plants() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        merge_builtin_plants(&mut conn).unwrap();
        conn.execute("DELETE FROM meta", []).unwrap();
        merge_builtin_plants(&mut conn).unwrap();

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM plants", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            usize::try_from(count).unwrap(),
            parse_builtin_plants().unwrap().plant.len()
        );
    }

    fn sample_plant() -> Plant {
        let mut plant = Plant::new();
        plant.common_name = "Test plant".into();
        plant.scientific_name = "Testus plantus".into();
        plant.layer = Layer::Shrub;
        plant.zones = Some((5, 8));
        plant.height_m = Some(1.5);
        plant.sun = vec![Sun::Partial];
        plant.water = Some(Water::Low);
        plant.functions = vec![Function::Food, Function::Pollinator];
        plant.edible_parts = vec![EdiblePart::Fruit];
        plant.notes = "Notes".into();
        plant
    }

    fn find(db: &Database, id: i64) -> Option<Plant> {
        db.plants()
            .unwrap()
            .into_iter()
            .find(|plant| plant.id == id)
    }

    #[test]
    fn insert_and_update_round_trip() {
        let db = Database::open_in_memory().unwrap();
        let mut plant = sample_plant();
        plant.id = db.insert_plant(&plant).unwrap();
        assert_eq!(find(&db, plant.id), Some(plant.clone()));

        plant.common_name = "Renamed".into();
        plant.zones = None;
        plant.functions = vec![Function::NitrogenFixer];
        plant.edible_parts.clear();
        db.update_plant(&plant).unwrap();
        assert_eq!(find(&db, plant.id), Some(plant));
    }

    #[test]
    fn deleting_user_plants_removes_them() {
        let db = Database::open_in_memory().unwrap();
        let id = db.insert_plant(&sample_plant()).unwrap();
        db.set_plant_image(id, Some(b"jpeg")).unwrap();
        db.delete_plant(id).unwrap();

        assert_eq!(find(&db, id), None);
        assert_eq!(db.restore_hidden_plants().unwrap(), 0);
        assert_eq!(find(&db, id), None);
        assert_eq!(db.plant_image(id).unwrap(), None);
    }

    #[test]
    fn deleting_builtin_plants_hides_them_until_restored() {
        let db = Database::open_in_memory().unwrap();
        let builtin = db
            .plants()
            .unwrap()
            .into_iter()
            .find(|p| p.builtin)
            .unwrap();

        db.delete_plant(builtin.id).unwrap();
        assert_eq!(find(&db, builtin.id), None);

        // Merging the built-in list again must not bring it back.
        db.conn().execute("DELETE FROM meta", []).unwrap();
        merge_builtin_plants(&mut db.conn()).unwrap();
        assert_eq!(find(&db, builtin.id), None);

        assert_eq!(db.restore_hidden_plants().unwrap(), 1);
        assert_eq!(find(&db, builtin.id), Some(builtin));
    }

    #[test]
    fn images_can_be_set_replaced_and_removed() {
        let db = Database::open_in_memory().unwrap();
        let id = db.insert_plant(&sample_plant()).unwrap();
        assert!(!find(&db, id).unwrap().has_image);

        db.set_plant_image(id, Some(b"first")).unwrap();
        db.set_plant_image(id, Some(b"second")).unwrap();
        assert!(find(&db, id).unwrap().has_image);
        assert_eq!(db.plant_image(id).unwrap().as_deref(), Some(&b"second"[..]));

        db.set_plant_image(id, None).unwrap();
        assert!(!find(&db, id).unwrap().has_image);
        assert_eq!(db.plant_image(id).unwrap(), None);
    }

    #[test]
    fn example_guilds_are_added_once() {
        let db = Database::open_in_memory().unwrap();
        let guilds = db.guilds().unwrap();
        assert_eq!(guilds.len(), EXAMPLE_GUILDS.len());

        let apple = guilds.iter().find(|g| g.name == "Apple guild").unwrap();
        assert_eq!(
            apple.members.len(),
            7,
            "every example plant key should exist"
        );
        let plants = db.plants().unwrap();
        let central = plants
            .iter()
            .find(|p| Some(p.id) == apple.central())
            .unwrap();
        assert_eq!(central.scientific_name, "Malus domestica");

        db.delete_guild(apple.id).unwrap();
        add_example_guilds(&mut db.conn()).unwrap();
        assert_eq!(db.guilds().unwrap().len(), EXAMPLE_GUILDS.len() - 1);
    }

    #[test]
    fn guilds_save_members_in_order() {
        let db = Database::open_in_memory().unwrap();
        let plants = db.plants().unwrap();
        let id = db.insert_guild("Mine").unwrap();
        let mut guild = Guild {
            id,
            name: "Renamed".into(),
            notes: "Some notes".into(),
            members: Vec::new(),
        };
        for plant in plants.iter().rev().take(3) {
            guild.add(plant.id);
        }
        guild.set_quantity(guild.members[1].plant_id, 5);
        guild.toggle_central(guild.members[2].plant_id);
        db.save_guild(&guild).unwrap();

        let saved = db
            .guilds()
            .unwrap()
            .into_iter()
            .find(|g| g.id == id)
            .unwrap();
        assert_eq!(saved, guild);
    }

    #[test]
    fn deleting_a_plant_removes_it_from_guilds() {
        let db = Database::open_in_memory().unwrap();
        let plant_id = db.insert_plant(&sample_plant()).unwrap();
        let id = db.insert_guild("Mine").unwrap();
        let mut guild = Guild {
            id,
            name: "Mine".into(),
            notes: String::new(),
            members: Vec::new(),
        };
        guild.add(plant_id);
        db.save_guild(&guild).unwrap();

        db.delete_plant(plant_id).unwrap();
        let saved = db
            .guilds()
            .unwrap()
            .into_iter()
            .find(|g| g.id == id)
            .unwrap();
        assert!(saved.members.is_empty());
    }

    #[test]
    fn areas_and_plantings_round_trip() {
        use crate::homestead::{Area, Planting, PlantingStatus};

        let db = Database::open_in_memory().unwrap();
        db.set_hardiness_zone(Some(6)).unwrap();

        let mut area = Area::new("Front bed".into());
        area.id = db.insert_area(&area).unwrap();
        area.kind = AreaKind::FoodForest;
        area.permaculture_zone = Some(1);
        area.size_m2 = Some(12.5);
        area.sun = Some(Sun::Partial);
        area.notes = "Slopes south.".into();
        db.update_area(&area).unwrap();

        let plant_id = db.plants().unwrap()[0].id;
        let mut planting = Planting::new(area.id, plant_id);
        planting.id = db.insert_plantings(&[planting.clone()]).unwrap()[0];
        planting.variety = "Early".into();
        planting.status = PlantingStatus::Growing;
        planting.planted_on = Some(jiff::civil::date(2026, 4, 15));
        db.update_planting(&planting).unwrap();

        let homestead = db.homestead().unwrap();
        assert_eq!(homestead.hardiness_zone, Some(6));
        assert_eq!(homestead.areas, vec![area.clone()]);
        assert_eq!(homestead.plantings, vec![planting]);

        db.delete_area(area.id).unwrap();
        assert!(db.homestead().unwrap().plantings.is_empty());

        db.set_hardiness_zone(None).unwrap();
        assert_eq!(db.homestead().unwrap().hardiness_zone, None);
    }

    #[test]
    fn plants_with_plantings_are_hidden_not_deleted() {
        use crate::homestead::{Area, Planting};

        let db = Database::open_in_memory().unwrap();
        let plant_id = db.insert_plant(&sample_plant()).unwrap();
        let area_id = db.insert_area(&Area::new("Bed".into())).unwrap();
        db.insert_plantings(&[Planting::new(area_id, plant_id)])
            .unwrap();

        db.delete_plant(plant_id).unwrap();
        assert_eq!(find(&db, plant_id), None, "hidden from the plant list");
        let hidden = db
            .all_plants()
            .unwrap()
            .into_iter()
            .find(|p| p.id == plant_id);
        assert!(hidden.is_some_and(|p| p.hidden), "kept for the homestead");
        assert_eq!(db.homestead().unwrap().plantings.len(), 1);
    }

    #[test]
    fn tasks_round_trip() {
        use crate::tasks::{GardenTask, Recurrence, TaskCategory};

        let db = Database::open_in_memory().unwrap();
        let mut task = GardenTask::new("Prune apples".into());
        task.id = db.insert_task(&task).unwrap();
        task.category = TaskCategory::Prune;
        task.due_on = Some(jiff::civil::date(2027, 2, 1));
        task.recurrence = Recurrence::Yearly;
        task.notes = "Before bud break.".into();
        db.update_task(&task).unwrap();
        assert_eq!(db.tasks().unwrap(), vec![task.clone()]);

        db.delete_task(task.id).unwrap();
        assert!(db.tasks().unwrap().is_empty());
    }

    #[test]
    fn completing_repeating_tasks_schedules_the_next() {
        use crate::tasks::{GardenTask, Recurrence};
        use jiff::civil::date;

        let db = Database::open_in_memory().unwrap();
        let mut task = GardenTask::new("Water seedlings".into());
        task.recurrence = Recurrence::Weekly;
        task.due_on = Some(date(2026, 6, 1));
        let id = db.insert_task(&task).unwrap();

        db.set_task_done(id, Some(date(2026, 6, 2))).unwrap();
        let tasks = db.tasks().unwrap();
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].done_on, Some(date(2026, 6, 2)));
        assert_eq!(tasks[1].due_on, Some(date(2026, 6, 8)));
        assert_eq!(tasks[1].done_on, None);

        // Un-completing doesn't schedule anything more.
        db.set_task_done(id, None).unwrap();
        assert_eq!(db.tasks().unwrap().len(), 2);
    }

    #[test]
    fn completing_a_planting_task_starts_the_planting() {
        use crate::homestead::{Area, Planting, PlantingStatus};
        use crate::tasks::{GardenTask, TaskCategory};
        use jiff::civil::date;

        let db = Database::open_in_memory().unwrap();
        let area_id = db.insert_area(&Area::new("Bed".into())).unwrap();
        let plant_id = db.plants().unwrap()[0].id;
        let planting_id = db
            .insert_plantings(&[Planting::new(area_id, plant_id)])
            .unwrap()[0];

        let mut task = GardenTask::new("Plant it".into());
        task.category = TaskCategory::Plant;
        task.planting_id = Some(planting_id);
        let id = db.insert_task(&task).unwrap();
        db.set_task_done(id, Some(date(2026, 4, 20))).unwrap();

        let planting = &db.homestead().unwrap().plantings[0];
        assert_eq!(planting.status, PlantingStatus::Growing);
        assert_eq!(planting.planted_on, Some(date(2026, 4, 20)));
    }

    #[test]
    fn journal_entries_and_photos_round_trip() {
        use crate::journal::{EntryKind, JournalEntry, NewPhoto, YieldUnit};
        use jiff::civil::date;

        let photo = |n: u8| NewPhoto {
            data: vec![n; 4],
            thumbnail: vec![n],
        };
        let db = Database::open_in_memory().unwrap();
        let plant_id = db.plants().unwrap()[0].id;

        let mut entry = JournalEntry::new(date(2026, 8, 1));
        entry.kind = EntryKind::Harvest;
        entry.text = "First figs.".into();
        entry.plant_id = Some(plant_id);
        entry.amount = Some(1.5);
        entry.unit = YieldUnit::Kilograms;
        entry.id = db
            .save_journal_entry(&entry, &[photo(1), photo(2), photo(3)])
            .unwrap();

        let saved = db.journal().unwrap();
        assert_eq!(saved.len(), 1);
        let ids = saved[0].photos.clone();
        assert_eq!(ids.len(), 3);
        entry.photos.clone_from(&ids);
        assert_eq!(saved[0], entry);
        assert_eq!(db.journal_photo(ids[1]).unwrap(), Some(vec![2; 4]));
        assert_eq!(
            db.journal_thumbnails(&ids[..1]).unwrap(),
            vec![(ids[0], vec![1])]
        );

        // Drop the first photo, swap the others and add one.
        entry.photos = vec![ids[2], ids[1]];
        db.save_journal_entry(&entry, &[photo(4)]).unwrap();
        let photos = db.journal().unwrap()[0].photos.clone();
        assert_eq!(photos.len(), 3);
        assert_eq!(&photos[..2], &[ids[2], ids[1]]);
        assert_eq!(db.journal_photo(ids[0]).unwrap(), None);
        assert_eq!(db.journal_photo(photos[2]).unwrap(), Some(vec![4; 4]));

        // A plant with harvests is hidden rather than deleted.
        db.delete_plant(plant_id).unwrap();
        assert!(
            db.all_plants()
                .unwrap()
                .iter()
                .any(|p| p.id == plant_id && p.hidden)
        );

        db.delete_journal_entry(entry.id).unwrap();
        assert!(db.journal().unwrap().is_empty());
        assert_eq!(db.journal_photo(photos[2]).unwrap(), None);
    }

    #[test]
    fn site_map_round_trips() {
        use crate::homestead::{Area, Planting};
        use crate::site_map::{Background, Point};

        let db = Database::open_in_memory().unwrap();
        let area_id = db.insert_area(&Area::new("Bed".into())).unwrap();
        let plant_id = db.plants().unwrap()[0].id;
        let planting_id = db
            .insert_plantings(&[Planting::new(area_id, plant_id)])
            .unwrap()[0];

        let outline = vec![
            Point::new(0.0, 0.0),
            Point::new(4.0, 0.0),
            Point::new(4.0, 1.5),
        ];
        db.set_area_outline(area_id, Some(&outline)).unwrap();
        db.set_planting_position(planting_id, Some(Point::new(1.0, 0.5)))
            .unwrap();
        db.set_planting_position(planting_id, Some(Point::new(2.0, 0.5)))
            .unwrap();
        let background = Background {
            width_m: 30.0,
            width_px: 300,
            height_px: 200,
        };
        db.set_site_map_image(Some((&[1, 2, 3], background)))
            .unwrap();
        db.set_site_map_width(40.0).unwrap();

        let map = db.site_map().unwrap();
        assert_eq!(map.outlines.get(&area_id), Some(&outline));
        assert_eq!(map.positions.get(&planting_id), Some(&Point::new(2.0, 0.5)));
        assert_eq!(map.background.map(|b| b.width_m), Some(40.0));
        assert_eq!(db.site_map_image().unwrap(), Some(vec![1, 2, 3]));

        // Removing a planting or area takes it off the map.
        db.delete_planting(planting_id).unwrap();
        db.delete_area(area_id).unwrap();
        db.set_site_map_image(None).unwrap();
        assert_eq!(db.site_map().unwrap(), crate::site_map::SiteMap::default());
    }
}
