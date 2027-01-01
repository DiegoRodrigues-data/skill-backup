//! Monta o plano de backup e de restore de um adaptador. Planejar não altera nada.
use crate::adapter::{Adapter, JsonBlock};
use crate::json;
use crate::paths::{encode, expand, glob, which};
use crate::sync::{self, Change, Kind, Source};
use std::fs;
use std::path::{Path, PathBuf};

pub struct Ctx {
    /// Home do usuário nesta máquina.
    pub home: PathBuf,
    /// Repositório de dados (onde ficam os espelhos).
    pub repo: PathBuf,
}

#[derive(Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    /// Pasta da cópia de segurança (só no restore).
    pub safety: Option<PathBuf>,
}

fn io<T>(r: std::io::Result<T>, p: &Path) -> Result<T, String> {
    r.map_err(|e| format!("{}: {e}", p.display()))
}

fn subdirs(dir: &Path) -> Result<Vec<String>, String> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut names: Vec<String> = io(fs::read_dir(dir), dir)?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    Ok(names)
}

impl Ctx {
    pub fn tool_home(&self, ad: &Adapter) -> PathBuf {
        expand(&ad.home, &self.home)
    }
    pub fn mirror(&self, ad: &Adapter) -> PathBuf {
        self.repo.join(&ad.mirror)
    }
    fn home_enc(&self) -> String {
        encode(&self.home.to_string_lossy())
    }
    /// A ferramenta existe nesta máquina?
    pub fn detected(&self, ad: &Adapter) -> bool {
        self.tool_home(ad).is_dir()
    }
    /// Há algo desta ferramenta no repositório?
    pub fn has_mirror(&self, ad: &Adapter) -> bool {
        self.mirror(ad).is_dir() || ad.json.iter().any(|j| self.repo.join(&j.mirror).is_file())
    }
}

fn bytes_change(kind: Kind, show: String, dst: PathBuf, content: String, private: bool) -> Change {
    Change { kind, show, dst, source: Some(Source::Bytes(content.into_bytes())), safety: None, private }
}

/// Pastas de memória desta máquina que entram no backup, com o caminho portátil de cada
/// uma (`projects/@HOME-…/memory`), e quantas ficaram de fora pelo filtro.
pub(crate) fn memory_dirs(ad: &Adapter, ctx: &Ctx) -> Result<(Vec<(PathBuf, String)>, usize), String> {
    let Some(m) = &ad.memories else { return Ok((Vec::new(), 0)) };
    let (base, enc) = (ctx.tool_home(ad).join(&m.dir), ctx.home_enc());
    let (mut dirs, mut ignored) = (Vec::new(), 0);
    for name in subdirs(&base)? {
        let src = base.join(&name).join(&m.subdir);
        // Memória vazia não entra (e não apaga o que já está no espelho).
        if !src.is_dir() || io(sync::scan(&src, &ad.exclude, &mut Vec::new()), &src)?.is_empty() {
            continue;
        }
        // O prefixo do home vira @HOME, para a memória servir em qualquer máquina.
        let portable = match name.strip_prefix(&enc) {
            Some("") => "@HOME".to_string(),
            Some(rest) if rest.starts_with('-') => format!("@HOME{rest}"),
            _ => name,
        };
        if m.ignore.iter().any(|g| glob(g, &portable)) {
            ignored += 1;
            continue;
        }
        dirs.push((src, format!("{}/{portable}/{}", m.dir, m.subdir)));
    }
    Ok((dirs, ignored))
}

/// Máquina -> repositório.
pub fn plan_backup(ad: &Adapter, ctx: &Ctx) -> Result<Plan, String> {
    let (home, mirror) = (ctx.tool_home(ad), ctx.mirror(ad));
    let mut plan = Plan::default();

    for f in &ad.files {
        let src = home.join(f);
        plan.changes.extend(io(sync::plan_file(&src, &mirror.join(f), f, true), &src)?);
    }
    for d in &ad.dirs {
        let src = home.join(d);
        if src.is_dir() {
            let found = sync::plan_dir(&src, &mirror.join(d), d, &ad.exclude, true, &mut plan.warnings);
            plan.changes.extend(io(found, &src)?);
        }
    }

    if let Some(m) = &ad.memories {
        let (dirs, ignored) = memory_dirs(ad, ctx)?;
        for (src, show) in dirs {
            let found = sync::plan_dir(&src, &mirror.join(&show), &show, &ad.exclude, true, &mut plan.warnings);
            plan.changes.extend(io(found, &src)?);
        }
        if ignored > 0 {
            plan.notes.push(format!("{ignored} projeto(s) com memória ignorado(s) pelo filtro {:?}", m.ignore));
        }
    }

    for jb in &ad.json {
        let src = expand(&jb.source, &ctx.home);
        if !src.is_file() {
            plan.notes.push(format!("sem {}", jb.source));
            continue;
        }
        let ext = json::extract(&io(fs::read_to_string(&src), &src)?, jb)?;
        plan.warnings.extend(ext.warnings);
        plan.notes.push(format!("{}: {} entrada(s) em {}", jb.key, ext.count, jb.mirror));
        let dst = ctx.repo.join(&jb.mirror);
        let kind = match fs::read_to_string(&dst) {
            Ok(old) if old == ext.content => continue,
            Ok(_) => Kind::Changed,
            Err(_) => Kind::New,
        };
        plan.changes.push(bytes_change(kind, jb.mirror.clone(), dst, ext.content, false));
    }
    Ok(plan)
}

fn safety_name(jb: &JsonBlock) -> String {
    let name = jb.source.rsplit('/').next().unwrap_or("arquivo.json");
    name.trim_start_matches('.').to_string()
}

/// Repositório -> máquina. Aditivo: sobrescreve e acrescenta, nunca apaga.
pub fn plan_restore(ad: &Adapter, ctx: &Ctx, stamp: &str) -> Result<Plan, String> {
    let (home, mirror) = (ctx.tool_home(ad), ctx.mirror(ad));
    let safety_root = home.join("backups").join(format!("pre-restore-{stamp}"));
    let mut plan = Plan { safety: Some(safety_root.clone()), ..Plan::default() };

    for f in &ad.files {
        let src = mirror.join(f);
        plan.changes.extend(io(sync::plan_file(&src, &home.join(f), f, false), &src)?);
    }
    for d in &ad.dirs {
        let src = mirror.join(d);
        let found = sync::plan_dir(&src, &home.join(d), d, &ad.exclude, false, &mut plan.warnings);
        plan.changes.extend(io(found, &src)?);
    }

    if let Some(m) = &ad.memories {
        let (base, enc) = (mirror.join(&m.dir), ctx.home_enc());
        for name in subdirs(&base)? {
            if m.ignore.iter().any(|g| glob(g, &name)) {
                continue;
            }
            // @HOME vira o home DESTA máquina.
            let local = match name.strip_prefix("@HOME") {
                Some(rest) if rest.is_empty() || rest.starts_with('-') => format!("{enc}{rest}"),
                _ => name.clone(),
            };
            let src = base.join(&name).join(&m.subdir);
            let show = format!("{}/{local}/{}", m.dir, m.subdir);
            let found = sync::plan_dir(&src, &home.join(&show), &show, &ad.exclude, false, &mut plan.warnings);
            plan.changes.extend(io(found, &src)?);
        }
    }

    for c in &mut plan.changes {
        if let Ok(rel) = c.dst.strip_prefix(&home) {
            c.safety = Some(safety_root.join(rel));
        }
    }

    for jb in &ad.json {
        let src = ctx.repo.join(&jb.mirror);
        if !src.is_file() {
            continue;
        }
        let dst = expand(&jb.source, &ctx.home);
        let current = fs::read_to_string(&dst).ok();
        let merged = json::merge(current.as_deref(), &io(fs::read_to_string(&src), &src)?, jb)?;
        if !merged.pending.is_empty() {
            plan.warnings.push(format!(
                "{} com segredo a preencher ({}) em {}: {}",
                jb.key,
                json::REDACTED,
                jb.source,
                merged.pending.join(", ")
            ));
        }
        if let Some(content) = merged.content {
            let kind = if current.is_some() { Kind::Changed } else { Kind::New };
            let show = format!("{} ({}: {})", jb.source, jb.key, merged.names.join(", "));
            let mut change = bytes_change(kind, show, dst, content, true);
            change.safety = Some(safety_root.join(safety_name(jb)));
            plan.changes.push(change);
        }
    }

    for r in &ad.requires {
        let applies = r.os.as_deref().is_none_or(|os| os == std::env::consts::OS);
        if applies && !which(&r.command) {
            plan.warnings.push(format!("{} não está instalado: {}", r.command, r.why));
        }
    }
    Ok(plan)
}

/// Executa o plano. Devolve quantas alterações foram aplicadas.
pub fn apply(plan: &Plan, prune_root: &Path) -> Result<usize, String> {
    for c in &plan.changes {
        io(sync::apply(c, prune_root), &c.dst)?;
    }
    Ok(plan.changes.len())
}

/// Depois do restore: scripts na raiz da ferramenta precisam ser executáveis.
pub fn fix_executables(ad: &Adapter, ctx: &Ctx) -> Result<(), String> {
    let home = ctx.tool_home(ad);
    if ad.executable.is_empty() || !home.is_dir() {
        return Ok(());
    }
    for entry in io(fs::read_dir(&home), &home)?.flatten() {
        let name = entry.file_name();
        let matches = name.to_str().is_some_and(|n| ad.executable.iter().any(|g| glob(g, n)));
        if matches && entry.file_type().is_ok_and(|t| t.is_file()) {
            io(sync::make_executable(&entry.path()), &entry.path())?;
        }
    }
    Ok(())
}
