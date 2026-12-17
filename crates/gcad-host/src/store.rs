use std::path::{Path, PathBuf};

pub const SCHEMA: i64 = 1;
const SCHEMA_KEY: &str = "schema";
const SECRET_WORDS: [&str; 5] = ["token", "secret", "password", "credential", "key"];

pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("GCAD_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    dirs::config_dir().map(|d| d.join("gcad"))
}

pub fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("GCAD_DATA_DIR") {
        return Some(PathBuf::from(dir));
    }
    dirs::data_dir().map(|d| d.join("gcad"))
}

pub fn is_secret(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|word| lower.contains(word))
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn at(path: impl Into<PathBuf>) -> Store {
        Store { path: path.into() }
    }

    pub fn default_path() -> Option<PathBuf> {
        config_dir().map(|d| d.join("view.toml"))
    }

    pub fn seed_path() -> Option<PathBuf> {
        config_dir().map(|d| d.join("config.toml"))
    }

    pub fn open() -> Option<Store> {
        let store = Self::default_path().map(Store::at)?;
        if !store.path.exists()
            && let Some(seed) = Self::seed_path().and_then(|p| std::fs::read_to_string(p).ok())
        {
            let _ = store.import(&seed);
        }
        Some(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn table(&self) -> toml::Table {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or_default()
    }

    pub fn version(&self) -> i64 {
        self.table()
            .get(SCHEMA_KEY)
            .and_then(toml::Value::as_integer)
            .unwrap_or(0)
    }

    pub fn get(&self, name: &str) -> Option<String> {
        self.table().get(name)?.as_str().map(str::to_string)
    }

    pub fn list(&self) -> Vec<(String, String)> {
        self.table()
            .into_iter()
            .filter(|(name, _)| name != SCHEMA_KEY)
            .filter_map(|(name, value)| Some((name, value.as_str()?.to_string())))
            .collect()
    }

    fn write(&self, mut table: toml::Table) -> std::io::Result<()> {
        table.insert(SCHEMA_KEY.into(), SCHEMA.into());
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.path, table.to_string())
    }

    pub fn set(&self, name: &str, value: &str) -> std::io::Result<()> {
        let mut table = self.table();
        table.insert(name.to_string(), value.into());
        self.write(table)
    }

    pub fn remove(&self, name: &str) -> std::io::Result<bool> {
        let mut table = self.table();
        let had = table.remove(name).is_some();
        if had {
            self.write(table)?;
        }
        Ok(had)
    }

    pub fn migrate(&self) -> std::io::Result<bool> {
        if self.version() >= SCHEMA || !self.path.exists() {
            return Ok(false);
        }
        self.write(self.table())?;
        Ok(true)
    }

    pub fn export(&self) -> String {
        let mut table = toml::Table::new();
        for (name, value) in self.list() {
            if !is_secret(&name) {
                table.insert(name, value.into());
            }
        }
        table.to_string()
    }

    pub fn import(&self, text: &str) -> Result<usize, String> {
        let incoming: toml::Table = text.parse().map_err(|e| format!("{e}"))?;
        let mut table = self.table();
        let mut count = 0;
        for (name, value) in incoming {
            if name == SCHEMA_KEY {
                continue;
            }
            let Some(text) = value.as_str() else {
                return Err(format!("`{name}` is not a text value"));
            };
            if is_secret(&name) {
                return Err(format!("`{name}` looks like a secret and is not imported"));
            }
            table.insert(name, text.into());
            count += 1;
        }
        self.write(table).map_err(|e| e.to_string())?;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gcad-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn a_value_set_is_read_back_and_listed() {
        let dir = sandbox("roundtrip");
        let store = Store::at(dir.join("view.toml"));
        store.set("units", "inch").expect("set");
        store.set("log.level", "debug").expect("set");
        assert_eq!(store.get("units").as_deref(), Some("inch"));
        assert_eq!(store.version(), SCHEMA);
        assert_eq!(store.list().len(), 2);
        assert!(store.remove("units").expect("remove"));
        assert_eq!(store.get("units"), None);
    }

    #[test]
    fn a_file_from_before_the_schema_key_is_migrated_and_keeps_its_values() {
        let dir = sandbox("migrate");
        let path = dir.join("view.toml");
        std::fs::write(&path, "units = \"mm\"\ncloud_size = \"3\"\n").expect("seed");
        let store = Store::at(&path);
        assert_eq!(store.version(), 0);
        assert!(store.migrate().expect("migrate"));
        assert_eq!(store.version(), SCHEMA);
        assert_eq!(store.get("units").as_deref(), Some("mm"));
        assert_eq!(store.get("cloud_size").as_deref(), Some("3"));
        assert!(!store.migrate().expect("again"));
    }

    #[test]
    fn a_seed_file_fills_an_empty_store_once_and_is_left_in_place() {
        let dir = sandbox("seed");
        let seed = dir.join("config.toml");
        std::fs::write(&seed, "units = \"inch\"\n").expect("seed");
        let store = Store::at(dir.join("view.toml"));
        store.import(&std::fs::read_to_string(&seed).expect("read")).expect("import");
        assert_eq!(store.get("units").as_deref(), Some("inch"));
        store.set("units", "mm").expect("set");
        assert_eq!(store.get("units").as_deref(), Some("mm"));
        assert!(seed.exists());
    }

    #[test]
    fn export_leaves_secrets_out_and_import_refuses_them() {
        let dir = sandbox("export");
        let store = Store::at(dir.join("view.toml"));
        store.set("units", "mm").expect("set");
        store.set("remote.token", "CANARY").expect("set");
        let exported = store.export();
        assert!(exported.contains("units"));
        assert!(!exported.contains("CANARY"));
        let other = Store::at(dir.join("other.toml"));
        assert_eq!(other.import(&exported), Ok(1));
        assert!(other.import("api_key = \"x\"").is_err());
    }
}
