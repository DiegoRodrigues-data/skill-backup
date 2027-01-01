use crate::paths::safe_rel;
use serde::Deserialize;
use std::path::Path;

/// Uma ferramenta de IA, descrita em TOML (ver adapters/*.toml).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adapter {
    pub id: String,
    pub name: String,
    /// Pasta da ferramenta na máquina; sempre começa com "~/".
    pub home: String,
    /// Pasta do espelho dentro do repositório de dados.
    pub mirror: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub dirs: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub executable: Vec<String>,
    pub memories: Option<Memories>,
    #[serde(default)]
    pub json: Vec<JsonBlock>,
    #[serde(default)]
    pub requires: Vec<Requirement>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Memories {
    pub dir: String,
    pub subdir: String,
    #[serde(default)]
    pub ignore: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonBlock {
    pub source: String,
    pub key: String,
    pub mirror: String,
    #[serde(default)]
    pub redact_in: Vec<String>,
    #[serde(default)]
    pub redact_names: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub command: String,
    pub why: String,
    pub os: Option<String>,
}

const BUILTIN: &[(&str, &str)] = &[
    ("claude.toml", include_str!("../adapters/claude.toml")),
    ("codex.toml", include_str!("../adapters/codex.toml")),
];

pub fn parse(origin: &str, text: &str) -> Result<Adapter, String> {
    let ad: Adapter = toml::from_str(text).map_err(|e| format!("adaptador {origin}: {e}"))?;
    ad.validate().map_err(|e| format!("adaptador {origin}: {e}"))?;
    Ok(ad)
}

impl Adapter {
    fn validate(&self) -> Result<(), String> {
        let home_ok = |p: &str| p.strip_prefix("~/").is_some_and(safe_rel);
        if self.id.is_empty() || !self.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("id deve ter só letras, números e '-'".into());
        }
        if !home_ok(&self.home) {
            return Err(format!("home deve começar com ~/ (recebido: {})", self.home));
        }
        let mut rels: Vec<&String> = vec![&self.mirror];
        rels.extend(&self.files);
        rels.extend(&self.dirs);
        if let Some(m) = &self.memories {
            rels.extend([&m.dir, &m.subdir]);
        }
        for j in &self.json {
            rels.push(&j.mirror);
            if !home_ok(&j.source) {
                return Err(format!("json.source deve começar com ~/ (recebido: {})", j.source));
            }
        }
        match rels.into_iter().find(|p| !safe_rel(p)) {
            Some(bad) => Err(format!("caminho inválido (precisa ser relativo, sem ..): {bad}")),
            None => Ok(()),
        }
    }
}

/// Adaptadores embutidos + os de `<repo>/adapters/*.toml` (que substituem pelo id).
pub fn load(repo: &Path) -> Result<Vec<Adapter>, String> {
    let mut all: Vec<Adapter> = Vec::new();
    for (name, text) in BUILTIN {
        all.push(parse(name, text)?);
    }
    let dir = repo.join("adapters");
    if let Ok(read) = std::fs::read_dir(&dir) {
        let mut paths: Vec<_> = read.flatten().map(|e| e.path()).collect();
        paths.retain(|p| p.extension().is_some_and(|e| e == "toml"));
        paths.sort();
        for p in paths {
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            let ad = parse(&p.display().to_string(), &text)?;
            match all.iter_mut().find(|a| a.id == ad.id) {
                Some(slot) => *slot = ad,
                None => all.push(ad),
            }
        }
    }
    Ok(all)
}
