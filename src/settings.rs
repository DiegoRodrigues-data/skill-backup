//! Preferências do app (modo da janela e destinos do backup). Nenhum segredo fica aqui:
//! o login do GitHub pertence ao `gh`, e o dos outros servidores ao git do sistema.
use crate::repo::config_file;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Modo Dev da janela (o padrão é o Simples).
    pub dev: bool,
    /// Pastas (Dropbox, Drive, disco externo…) que recebem uma cópia a cada backup.
    pub folders: Vec<PathBuf>,
    /// Commit e push automáticos depois de cada backup.
    pub push: bool,
}

fn file() -> Option<PathBuf> {
    Some(config_file()?.with_file_name("config.json"))
}

pub fn load() -> Result<Settings, String> {
    let Some(path) = file().filter(|p| p.is_file()) else { return Ok(Settings::default()) };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn save(s: &Settings) -> Result<(), String> {
    let path = file().ok_or("não consegui descobrir a pasta do usuário")?;
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    let write = || {
        std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
        std::fs::write(&path, text + "\n")
    };
    write().map_err(|e| format!("{}: {e}", path.display()))
}
