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

    /// Every plant, ordered by common name.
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
                    sun_full, sun_partial, sun_shade, water, notes, builtin_key
             FROM plants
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
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(plants)
    }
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

    let id = tx.last_insert_rowid();
    for function in &plant.functions {
        tx.execute(
            "INSERT OR IGNORE INTO plant_functions (plant_id, function) VALUES (?1, ?2)",
            params![id, function.as_str()],
        )?;
    }
    for part in &plant.edible_parts {
        tx.execute(
            "INSERT OR IGNORE INTO plant_edible_parts (plant_id, part) VALUES (?1, ?2)",
            params![id, part.as_str()],
        )?;
    }
    Ok(())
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
}
