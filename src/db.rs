// SPDX-License-Identifier: MPL-2.0

//! Local SQLite storage.
//!
//! The database lives in the user's data directory
//! (`~/.local/share/<APP_ID>/permacosmic.db`). The schema is upgraded with
//! migrations tracked by SQLite's `user_version`, and the built-in plant list from
//! `resources/plants.toml` is merged in whenever its version increases.

use crate::plant::{EdiblePart, Function, Layer, Lifecycle, Plant, Sun, Water};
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
];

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
                    EXISTS (SELECT 1 FROM plant_images WHERE plant_id = plants.id)
             FROM plants
             WHERE hidden = 0
             ORDER BY common_name COLLATE NOCASE",
        )?;
        let plants = stmt
            .query_map([], |row| {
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

    /// Removes a plant. Built-in plants are hidden instead of deleted, so that merging a
    /// newer built-in plant list doesn't bring them back.
    pub fn delete_plant(&self, id: i64) -> Result<()> {
        let conn = self.conn();
        conn.execute(
            "UPDATE plants SET hidden = 1, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1 AND builtin_key IS NOT NULL",
            [id],
        )?;
        conn.execute(
            "DELETE FROM plants WHERE id = ?1 AND builtin_key IS NULL",
            [id],
        )?;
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
}
