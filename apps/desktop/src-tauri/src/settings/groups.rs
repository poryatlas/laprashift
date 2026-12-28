use super::*;

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Group {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) keys: Vec<String>,
}

impl Preferences {
    pub(super) fn validate_groups(&self) -> Result<()> {
        if self.groups.len() > 12 {
            return Err("group_full");
        }
        for (index, group) in self.groups.iter().enumerate() {
            Endpoint {
                id: group.id,
                name: group.name.clone(),
                port: 1,
            }
            .validate(&[])
            .map_err(|_| "group_name")?;
            let prior = &self.groups[..index];
            if prior
                .iter()
                .any(|g| g.name.to_lowercase() == group.name.to_lowercase())
            {
                return Err("group_duplicate");
            }
            if group.id == 0
                || prior.iter().any(|g| g.id == group.id)
                || group.keys.is_empty()
                || group.keys.len() > self.entries.len()
                || group.keys.iter().enumerate().any(|(i, k)| {
                    group.keys[..i].contains(k) || !self.entries.iter().any(|e| e.key == *k)
                })
            {
                return Err("group_changed");
            }
        }
        Ok(())
    }

    pub(super) fn prune_groups(&mut self) {
        for group in &mut self.groups {
            group
                .keys
                .retain(|key| self.entries.iter().any(|entry| entry.key == *key));
        }
        self.groups.retain(|g| !g.keys.is_empty());
    }

    fn edit_group(
        &mut self,
        previous: Option<Group>,
        name: String,
        keys: Vec<String>,
    ) -> Result<()> {
        if let Some(old) = previous {
            let slot = self
                .groups
                .iter_mut()
                .find(|g| **g == old)
                .ok_or("group_changed")?;
            *slot = Group {
                id: old.id,
                name,
                keys,
            };
        } else {
            let id = self
                .groups
                .iter()
                .map(|g| g.id)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("group_full")?;
            self.groups.push(Group { id, name, keys });
        }
        self.version = 3;
        self.validate_groups()
    }
}

pub(crate) fn shortcuts(app: &tauri::AppHandle) -> Result<(Vec<Saved>, Vec<Group>)> {
    let state = app.state::<State>();
    let store = state.lock().map_err(|_| "settings_unavailable")?;
    if let Some(reason) = store.warning {
        return Err(reason);
    }
    Ok((store.prefs.entries.clone(), store.prefs.groups.clone()))
}

#[tauri::command]
pub(crate) async fn save_group(
    app: tauri::AppHandle,
    previous: Option<Group>,
    name: String,
    keys: Vec<String>,
) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        change(&app, |prefs| prefs.edit_group(previous, name, keys))
    })
    .await
    .map_err(|_| "settings_write")?
}

#[tauri::command]
pub(crate) async fn remove_group(app: tauri::AppHandle, group: Group) -> Result<View> {
    tauri::async_runtime::spawn_blocking(move || {
        change(&app, |prefs| {
            let i = prefs
                .groups
                .iter()
                .position(|g| *g == group)
                .ok_or("group_changed")?;
            prefs.groups.remove(i);
            Ok(())
        })
    })
    .await
    .map_err(|_| "settings_write")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn group_validation_migration_and_rebinding() {
        let mut p = Preferences::default();
        let key = "a".repeat(64);
        let mut item = Saved {
            key: key.clone(),
            path: r"C:\test.exe".into(),
            port: None,
            endpoint: None,
            skydive: false,
        };
        p.put(item.clone()).unwrap();
        let keys = vec![key.clone()];
        assert_eq!(
            p.clone().edit_group(None, "空".into(), vec![]),
            Err("group_changed")
        );
        assert_eq!(
            p.clone()
                .edit_group(None, "重复".into(), vec![key.clone(), key]),
            Err("group_changed")
        );
        p.edit_group(None, "Work".into(), keys.clone()).unwrap();
        let old = p.groups[0].clone();
        assert_eq!(
            p.clone().edit_group(None, "work".into(), keys.clone()),
            Err("group_duplicate")
        );
        p.edit_group(Some(old.clone()), "常用".into(), keys.clone())
            .unwrap();
        assert_eq!(
            p.clone().edit_group(Some(old), "旧".into(), keys),
            Err("group_changed")
        );
        p.save_endpoint(None, "Test".into(), 10808, &[]).unwrap();
        assert_eq!(p.version, 3);
        assert_eq!(
            Preferences::decode(&serde_json::to_vec(&p).unwrap()),
            Ok(p.clone())
        );
        let mut invalid = p.clone();
        invalid.version = 2;
        assert_eq!(
            Preferences::decode(&serde_json::to_vec(&invalid).unwrap()),
            Err("settings_damaged")
        );
        item.key = "b".repeat(64);
        p.put(item).unwrap();
        assert!(p.groups.is_empty());
    }
}
