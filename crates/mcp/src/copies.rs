//! Output paths are entirely server-owned. A client gets a number that
//! reopens a copy during this connection, never a path it can traverse.
use crate::session::Session;
use anyhow::{Context, Result, ensure};
use rmcp::model::CallToolResult;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use xsource::Scene;

fn directory(parent: &Path, child: &str) -> Result<PathBuf> {
    let path = parent.join(child);
    match fs::create_dir(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    ensure!(
        path.is_dir() && path.canonicalize()? == path,
        "Каталог копий не должен быть ссылкой"
    );
    Ok(path)
}

impl Session {
    pub fn save(&mut self) -> Result<CallToolResult> {
        self.editing()?;
        let root = &self.settings.root;
        let container = directory(&directory(root, ".local")?, "mcp")?;
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let id = u32::try_from(self.copies.len())?
            .checked_add(1)
            .context("Слишком много копий")?;
        let folder = container.join(format!("scene-{time}-{}-{id}", std::process::id()));
        // Atomic directory creation gives each save a fresh destination.
        // Never call Scene::save on an existing user file.
        fs::create_dir(&folder)?;
        let file = folder.join("scene.xscene");
        self.edit.save(&file)?;
        let scene = Scene::load(&file)?;
        ensure!(
            scene.entities.len() == self.edit.entities.len() && scene.name == self.edit.name,
            "При повторном чтении изменились имя или число сущностей"
        );
        let relative = file.strip_prefix(root)?;
        let result = CallToolResult::structured(
            json!({"copy_id":id,"relative_path":relative,"verified":true}),
        );
        self.copies.push(file);
        Ok(result)
    }

    pub fn load_copy(&self, id: u32) -> Result<Scene> {
        let file = id
            .checked_sub(1)
            .and_then(|i| self.copies.get(i as usize))
            .context("Нет такой копии в этом подключении")?;
        ensure!(file.canonicalize()? == *file, "Путь к копии изменился");
        Scene::load(file)
    }
}
