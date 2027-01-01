//! Inventário: tudo que o adaptador cobre, agrupado em módulos (uma skill, uma memória,
//! um arquivo de configuração), com a situação de cada um entre a máquina e o repositório.
use crate::adapter::Adapter;
use crate::engine::{memory_dirs, Ctx, Plan};
use crate::paths::{expand, glob};
use crate::sync::{scan, Kind};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Skill,
    Memory,
    Plugin,
    Config,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Synced,
    /// Ainda não está no repositório.
    New,
    Changed,
    /// Está no repositório, mas não nesta máquina.
    RepoOnly,
}

#[derive(Debug, Clone)]
pub struct Module {
    pub category: Category,
    pub name: String,
    /// Caminho relativo à pasta da ferramenta (memórias usam @HOME).
    pub path: String,
    pub files: usize,
    pub synced: usize,
    pub bytes: u64,
    pub status: Status,
}

impl Module {
    /// O arquivo (no formato de `Change::show`) pertence a este módulo?
    pub fn contains(&self, show: &str) -> bool {
        show.strip_prefix(&self.path).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

fn add(out: &mut BTreeMap<String, u64>, root: &Path, rel: &str, exclude: &[String]) -> Result<(), String> {
    let path = root.join(rel);
    let found = scan(&path, exclude, &mut Vec::new()).map_err(|e| format!("{}: {e}", path.display()))?;
    out.extend(found.into_iter().map(|(f, e)| (format!("{rel}/{f}"), e.size)));
    Ok(())
}

fn add_files(out: &mut BTreeMap<String, u64>, root: &Path, files: &[String]) {
    for f in files {
        if let Some(md) = std::fs::metadata(root.join(f)).ok().filter(|m| m.is_file()) {
            out.insert(f.clone(), md.len());
        }
    }
}

/// Módulo a que um arquivo pertence: (categoria, caminho do módulo, nome).
fn classify(ad: &Adapter, rel: &str) -> (Category, String, String) {
    if let Some(m) = &ad.memories {
        if let Some((project, _)) = rel.strip_prefix(&format!("{}/", m.dir)).and_then(|r| r.split_once('/')) {
            let name = project.strip_prefix("@HOME-").unwrap_or(project).to_string();
            return (Category::Memory, format!("{}/{project}/{}", m.dir, m.subdir), name);
        }
    }
    if let Some(dir) = ad.dirs.iter().find(|d| rel.strip_prefix(d.as_str()).is_some_and(|r| r.starts_with('/'))) {
        let name = rel[dir.len() + 1..].split('/').next().unwrap_or_default().to_string();
        let category = if dir == "skills" { Category::Skill } else { Category::Other };
        return (category, format!("{dir}/{name}"), name);
    }
    let category = if rel.starts_with("plugins/") { Category::Plugin } else { Category::Config };
    (category, rel.to_string(), rel.rsplit('/').next().unwrap_or(rel).to_string())
}

/// `backup` é o plano de backup já calculado (`None` se a ferramenta não está na máquina).
pub fn build(ad: &Adapter, ctx: &Ctx, backup: Option<&Plan>) -> Result<Vec<Module>, String> {
    let (home, mirror) = (ctx.tool_home(ad), ctx.mirror(ad));
    let (mut local, mut saved) = (BTreeMap::new(), BTreeMap::new());
    for (root, out) in [(&home, &mut local), (&mirror, &mut saved)] {
        add_files(out, root, &ad.files);
        for d in &ad.dirs {
            add(out, root, d, &ad.exclude)?;
        }
    }
    if let Some(m) = &ad.memories {
        for (src, show) in memory_dirs(ad, ctx)?.0 {
            let found = scan(&src, &ad.exclude, &mut Vec::new()).map_err(|e| format!("{}: {e}", src.display()))?;
            local.extend(found.into_iter().map(|(f, e)| (format!("{show}/{f}"), e.size)));
        }
        let mut all = BTreeMap::new();
        add(&mut all, &mirror, &m.dir, &ad.exclude)?;
        let ignored = |rel: &str| {
            let project = rel[m.dir.len() + 1..].split('/').next().unwrap_or_default();
            m.ignore.iter().any(|g| glob(g, project))
        };
        saved.extend(all.into_iter().filter(|(rel, _)| !ignored(rel)));
    }

    for jb in &ad.json {
        let size = std::fs::metadata(ctx.repo.join(&jb.mirror)).ok().map(|m| m.len());
        if let Some(size) = size {
            saved.insert(jb.mirror.clone(), size);
        }
        if expand(&jb.source, &ctx.home).is_file() {
            local.insert(jb.mirror.clone(), size.unwrap_or(0));
        }
    }

    let pending: BTreeSet<&str> = backup
        .iter()
        .flat_map(|p| &p.changes)
        .filter(|c| c.kind != Kind::Removed)
        .map(|c| c.show.as_str())
        .collect();

    // (módulo, arquivos na máquina, arquivos no repositório)
    let mut modules: BTreeMap<(Category, String), (Module, usize, usize)> = BTreeMap::new();
    let all: BTreeSet<&String> = local.keys().chain(saved.keys()).collect();
    for rel in all {
        let (category, path, name) = classify(ad, rel);
        let (module, on_local, on_repo) = modules.entry((category, path.clone())).or_insert_with(|| {
            (Module { category, name, path, files: 0, synced: 0, bytes: 0, status: Status::Synced }, 0, 0)
        });
        let (here, there) = (local.get(rel), saved.get(rel));
        module.files += 1;
        module.bytes += here.or(there).copied().unwrap_or(0);
        *on_local += here.is_some() as usize;
        *on_repo += there.is_some() as usize;
        if here.is_some() && there.is_some() && !pending.contains(rel.as_str()) {
            module.synced += 1;
        }
    }
    Ok(modules
        .into_values()
        .map(|(mut m, on_local, on_repo)| {
            m.status = match (on_local, on_repo) {
                (0, _) => Status::RepoOnly,
                (_, 0) => Status::New,
                _ if m.synced == m.files => Status::Synced,
                _ => Status::Changed,
            };
            m
        })
        .collect())
}

/// Quantos plugins o arquivo de plugins instalados da ferramenta lista.
pub fn plugin_count(ad: &Adapter, ctx: &Ctx) -> usize {
    let Some(file) = ad.files.iter().find(|f| f.ends_with("installed_plugins.json")) else { return 0 };
    std::fs::read_to_string(ctx.tool_home(ad).join(file))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("plugins")?.as_object().map(|m| m.len()))
        .unwrap_or(0)
}
