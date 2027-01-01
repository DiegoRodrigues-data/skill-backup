//! Comparação e cópia de árvores de arquivos (o papel que o rsync tinha nos scripts).
use crate::paths::glob;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    New,
    Changed,
    Removed,
}

#[derive(Debug, Clone)]
pub enum Source {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// Uma alteração planejada. Nada é tocado até `apply`.
#[derive(Debug, Clone)]
pub struct Change {
    pub kind: Kind,
    /// Caminho mostrado ao usuário.
    pub show: String,
    pub dst: PathBuf,
    pub source: Option<Source>,
    /// Para onde copiar o `dst` atual antes de sobrescrever (restore).
    pub safety: Option<PathBuf>,
    /// Gravar com permissão 600 (arquivos com segredos).
    pub private: bool,
}

pub struct Entry {
    pub size: u64,
    pub mtime: Option<SystemTime>,
    pub exec: bool,
}

#[cfg(unix)]
fn is_exec(md: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    md.permissions().mode() & 0o111 != 0
}
#[cfg(not(unix))]
fn is_exec(_: &fs::Metadata) -> bool {
    false
}

/// "/x/" = pasta x só na raiz; "x/" = pasta x em qualquer nível; "*.y" = nome em qualquer nível.
fn excluded(filter: &[String], name: &str, is_dir: bool, depth: usize) -> bool {
    filter.iter().any(|raw| {
        let (anchored, p) = match raw.strip_prefix('/') {
            Some(r) => (true, r),
            None => (false, raw.as_str()),
        };
        let (dir_only, p) = match p.strip_suffix('/') {
            Some(r) => (true, r),
            None => (false, p),
        };
        (!anchored || depth == 0) && (!dir_only || is_dir) && glob(p, name)
    })
}

fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    filter: &[String],
    out: &mut BTreeMap<String, Entry>,
    warnings: &mut Vec<String>,
) -> io::Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
            warnings.push(format!("nome não UTF-8 ignorado em {}", dir.display()));
            continue;
        };
        let ft = item.file_type()?;
        if excluded(filter, &name, ft.is_dir(), depth) {
            continue;
        }
        let rel = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if ft.is_dir() {
            walk(&item.path(), &rel, depth + 1, filter, out, warnings)?;
        } else if ft.is_file() {
            let md = item.metadata()?;
            out.insert(rel, Entry { size: md.len(), mtime: md.modified().ok(), exec: is_exec(&md) });
        } else {
            warnings.push(format!("link simbólico ignorado: {}", item.path().display()));
        }
    }
    Ok(())
}

/// Arquivos sob `root` (caminho relativo com '/'), já sem os excluídos.
pub fn scan(root: &Path, filter: &[String], warnings: &mut Vec<String>) -> io::Result<BTreeMap<String, Entry>> {
    let mut out = BTreeMap::new();
    if root.is_dir() {
        walk(root, "", 0, filter, &mut out, warnings)?;
    }
    Ok(out)
}

fn entry_of(path: &Path) -> Option<Entry> {
    let md = fs::metadata(path).ok()?;
    md.is_file().then(|| Entry { size: md.len(), mtime: md.modified().ok(), exec: is_exec(&md) })
}

/// Checagem rápida (tamanho + data) e, se a data divergir, comparação do conteúdo.
/// `mirror`: o destino deve ficar idêntico (backup). Sem ele (restore), um destino que
/// já é executável não conta como diferença — o restore liga esse bit por conta própria.
fn differs(src: &Path, s: &Entry, dst: &Path, d: &Entry, mirror: bool) -> io::Result<bool> {
    let exec_differs = if mirror { s.exec != d.exec } else { s.exec && !d.exec };
    if s.size != d.size || exec_differs {
        return Ok(true);
    }
    if s.mtime.is_some() && s.mtime == d.mtime {
        return Ok(false);
    }
    Ok(fs::read(src)? != fs::read(dst)?)
}

fn change(kind: Kind, show: String, src: Option<&Path>, dst: PathBuf) -> Change {
    let source = src.map(|p| Source::File(p.to_path_buf()));
    Change { kind, show, dst, source, safety: None, private: false }
}

/// Um arquivo solto: `None` quando a origem não existe ou já está igual.
pub fn plan_file(src: &Path, dst: &Path, show: &str, mirror: bool) -> io::Result<Option<Change>> {
    let Some(s) = entry_of(src) else { return Ok(None) };
    let kind = match entry_of(dst) {
        None => Kind::New,
        Some(d) if differs(src, &s, dst, &d, mirror)? => Kind::Changed,
        Some(_) => return Ok(None),
    };
    Ok(Some(change(kind, show.to_string(), Some(src), dst.to_path_buf())))
}

/// Uma pasta. Com `delete`, o destino vira espelho exato da origem filtrada
/// (o que não está na origem, ou está excluído, sai do destino).
pub fn plan_dir(
    src: &Path,
    dst: &Path,
    show: &str,
    filter: &[String],
    delete: bool,
    warnings: &mut Vec<String>,
) -> io::Result<Vec<Change>> {
    let s = scan(src, filter, warnings)?;
    let d = scan(dst, if delete { &[] } else { filter }, &mut Vec::new())?;
    let mut out = Vec::new();
    for (rel, se) in &s {
        let (sp, dp) = (src.join(rel), dst.join(rel));
        let kind = match d.get(rel) {
            None => Kind::New,
            Some(de) if differs(&sp, se, &dp, de, delete)? => Kind::Changed,
            Some(_) => continue,
        };
        out.push(change(kind, format!("{show}/{rel}"), Some(&sp), dp));
    }
    if delete {
        for rel in d.keys().filter(|r| !s.contains_key(*r)) {
            out.push(change(Kind::Removed, format!("{show}/{rel}"), None, dst.join(rel)));
        }
    }
    Ok(out)
}

fn keep_mtime(from: &Path, to: &Path) {
    if let Ok(m) = fs::metadata(from).and_then(|md| md.modified()) {
        let _ = fs::File::options().write(true).open(to).and_then(|f| f.set_modified(m));
    }
}

fn copy_file(src: &Path, dst: &Path) -> io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::copy(src, dst).is_err() {
        // destino somente-leitura: remove e tenta de novo
        let _ = fs::remove_file(dst);
        fs::copy(src, dst)?;
    }
    keep_mtime(src, dst);
    Ok(())
}

/// Grava em arquivo temporário ao lado e renomeia (nunca deixa o destino pela metade).
fn write_atomic(dst: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut name = dst.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".skill-backup-tmp-{}", std::process::id()));
    let tmp = dst.with_file_name(name);
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = private;
    fs::rename(&tmp, dst).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Executa uma alteração. `prune_root` limita a limpeza de pastas que ficaram vazias.
pub fn apply(c: &Change, prune_root: &Path) -> io::Result<()> {
    if let Some(safety) = &c.safety {
        if c.dst.is_file() {
            copy_file(&c.dst, safety)?;
        }
    }
    match (c.kind, &c.source) {
        (Kind::Removed, _) => {
            fs::remove_file(&c.dst)?;
            let mut dir = c.dst.parent();
            while let Some(d) = dir {
                if d == prune_root || !d.starts_with(prune_root) || fs::remove_dir(d).is_err() {
                    break;
                }
                dir = d.parent();
            }
            Ok(())
        }
        (_, Some(Source::File(src))) => copy_file(src, &c.dst),
        (_, Some(Source::Bytes(b))) => write_atomic(&c.dst, b, c.private),
        (_, None) => Ok(()),
    }
}

/// Liga o bit de execução (sem efeito no Windows).
pub fn make_executable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perm = fs::metadata(path)?.permissions();
        if perm.mode() & 0o111 != 0o111 {
            perm.set_mode(perm.mode() | 0o111);
            fs::set_permissions(path, perm)?;
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
