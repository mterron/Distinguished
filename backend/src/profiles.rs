use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub server: String,
    pub username: String,
    pub page_size: Option<i32>,
}

impl Profile {
    fn from_json(value: &Value) -> Option<Self> {
        let id = value.get("id")?.as_str()?;
        Some(Self {
            id: uuid::Uuid::parse_str(id)
                .map(|id| id.to_string().to_uppercase())
                .unwrap_or_else(|_| new_id()),
            name: value.get("name")?.as_str()?.to_owned(),
            server: value.get("server")?.as_str()?.to_owned(),
            username: value.get("username")?.as_str()?.to_owned(),
            page_size: value
                .get("pageSize")
                .and_then(Value::as_i64)
                .map(|v| v.clamp(1, 1000) as i32),
        })
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({"id": self.id, "name": self.name, "server": self.server, "username": self.username});
        if let Some(size) = self.page_size {
            value["pageSize"] = json!(size);
        }
        value
    }
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

pub fn directory() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/Distinguished"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("Distinguished"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|h| h.join(".config")))
            .map(|p| p.join("distinguished"))
    }
}

pub fn file() -> Option<PathBuf> {
    directory().map(|d| d.join("connections.json"))
}

fn legacy_file() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/DirectoryLens/connections.json"))
    } else {
        None
    }
}

pub fn load() -> Result<Vec<Profile>, String> {
    let primary = file().ok_or("No configuration directory is available")?;
    load_first(
        &[Some(primary), legacy_file()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
    )
}

pub fn load_first(paths: &[PathBuf]) -> Result<Vec<Profile>, String> {
    for path in paths.iter().filter(|p| p.exists()) {
        let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let rows: Vec<Value> =
            serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", path.display()))?;
        return rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                Profile::from_json(row).ok_or_else(|| {
                    format!(
                        "{}: saved connection {} is missing a required field",
                        path.display(),
                        index + 1
                    )
                })
            })
            .collect();
    }
    Ok(Vec::new())
}

pub fn save(profiles: &[Profile]) -> Result<(), String> {
    save_to(
        &file().ok_or("No configuration directory is available")?,
        profiles,
    )
}

pub fn save_to(path: &Path, profiles: &[Profile]) -> Result<(), String> {
    fs::create_dir_all(path.parent().ok_or("Invalid profile path")?).map_err(|e| e.to_string())?;
    let rows: Vec<Value> = profiles.iter().map(Profile::to_json).collect();
    let data = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
    let temporary = path.with_extension("json.tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary).map_err(|e| e.to_string())?;
    file.write_all(&data)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    fs::rename(&temporary, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("distinguished-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn profile(name: &str) -> Profile {
        Profile {
            id: new_id(),
            name: name.into(),
            server: "ldaps://dc:636".into(),
            username: "REALM\\u".into(),
            page_size: Some(200),
        }
    }

    #[test]
    fn round_trip_never_writes_a_password() {
        let path = scratch("roundtrip").join("connections.json");
        let profiles = vec![
            profile("A"),
            Profile {
                page_size: None,
                ..profile("B")
            },
        ];
        save_to(&path, &profiles).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.to_lowercase().contains("password"));
        assert_eq!(load_first(&[path]).unwrap(), profiles);
    }

    #[test]
    fn falls_back_to_legacy_file_and_ignores_unknown_fields() {
        let dir = scratch("legacy");
        let legacy = dir.join("legacy.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&legacy, r#"[{"id":"1","name":"Old","server":"ldaps://x","username":"u","password":"ignored","extra":1}]"#).unwrap();
        let loaded = load_first(&[dir.join("missing.json"), legacy]).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Old");
        assert!(!loaded[0].to_json().to_string().contains("password"));
    }

    #[test]
    fn missing_files_load_as_empty() {
        assert!(
            load_first(&[scratch("none").join("x.json")])
                .unwrap()
                .is_empty()
        );
    }

    #[cfg(unix)]
    #[test]
    fn profile_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = scratch("mode").join("connections.json");
        save_to(&path, &[profile("A")]).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn invalid_ids_are_replaced_and_valid_ids_are_normalised() {
        let legacy = json!({"id":"1","name":"n","server":"s","username":"u"});
        let replaced = Profile::from_json(&legacy).unwrap().id;
        assert!(uuid::Uuid::parse_str(&replaced).is_ok());
        let valid = json!({"id":"0b5f3a1e-8c4d-4e2a-9f61-2d7c8b9a0e13","name":"n","server":"s","username":"u"});
        assert_eq!(
            Profile::from_json(&valid).unwrap().id,
            "0B5F3A1E-8C4D-4E2A-9F61-2D7C8B9A0E13"
        );
    }

    #[test]
    fn a_malformed_row_fails_the_load_instead_of_being_dropped() {
        let dir = scratch("malformed");
        let path = dir.join("connections.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            &path,
            r#"[{"id":"1","name":"Good","server":"ldaps://x","username":"u"},{"id":"2","name":"Bad"}]"#,
        )
        .unwrap();
        let error = load_first(&[path]).unwrap_err();
        assert!(error.contains("saved connection 2"));
    }

    #[test]
    fn page_size_is_clamped_on_load() {
        let value = json!({"id":"1","name":"n","server":"s","username":"u","pageSize":99999});
        assert_eq!(Profile::from_json(&value).unwrap().page_size, Some(1000));
    }
}
