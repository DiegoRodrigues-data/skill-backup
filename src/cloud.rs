//! Cópia do repositório para pastas sincronizadas (Dropbox, Google Drive, OneDrive, iCloud)
//! ou qualquer outra pasta. Quem envia para a nuvem é o aplicativo do próprio serviço.
use crate::sync;
use std::fs;
use std::path::{Path, PathBuf};

/// Subpasta criada no destino; o app só mexe dentro dela.
pub const SUBDIR: &str = "Skill Backup";

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    all.sort();
    all
}

/// A raiz do Google Drive não aceita arquivos: eles vão em "Meu Drive".
fn drive_root(dir: PathBuf) -> Option<PathBuf> {
    ["Meu Drive", "My Drive"].iter().map(|n| dir.join(n)).find(|p| p.is_dir())
}

/// Serviço a que uma pasta pertence, pelo caminho.
pub fn service(path: &Path) -> &'static str {
    let text = path.to_string_lossy().to_lowercase();
    let known = [
        ("dropbox", "Dropbox"),
        ("googledrive", "Google Drive"),
        ("google drive", "Google Drive"),
        ("my drive", "Google Drive"),
        ("meu drive", "Google Drive"),
        ("onedrive", "OneDrive"),
        ("com~apple~clouddocs", "iCloud Drive"),
    ];
    known.iter().find(|(key, _)| text.contains(key)).map_or("Pasta", |(_, name)| name)
}

/// Pastas de nuvem encontradas nesta máquina.
pub fn detect(home: &Path) -> Vec<Folder> {
    let mut found: Vec<PathBuf> = ["Dropbox", "OneDrive"].iter().map(|n| home.join(n)).collect();
    found.extend(["Google Drive", "GoogleDrive"].iter().filter_map(|n| drive_root(home.join(n))));
    if cfg!(target_os = "macos") {
        for dir in children(&home.join("Library/CloudStorage")) {
            let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if name.starts_with("GoogleDrive") {
                found.extend(drive_root(dir));
            } else if name.starts_with("Dropbox") || name.starts_with("OneDrive") {
                found.push(dir);
            }
        }
        found.push(home.join("Library/Mobile Documents/com~apple~CloudDocs"));
    }
    if cfg!(windows) {
        found.extend(std::env::var_os("OneDrive").map(PathBuf::from));
        found.extend(('D'..='Z').filter_map(|l| drive_root(PathBuf::from(format!("{l}:\\")))));
    }
    let mut seen = Vec::new();
    found.retain(|p| {
        let real = fs::canonicalize(p).unwrap_or_default();
        let new = p.is_dir() && !seen.contains(&real);
        seen.push(real);
        new
    });
    found.into_iter().map(|path| Folder { name: service(&path).into(), path }).collect()
}

/// Recusa destinos que fariam o backup copiar a si mesmo.
pub fn check(repo: &Path, folder: &Path) -> Result<(), String> {
    let real = |p: &Path| fs::canonicalize(p).map_err(|_| format!("pasta não disponível: {}", p.display()));
    let (repo, folder) = (real(repo)?, real(folder)?);
    let dest = folder.join(SUBDIR);
    if folder.starts_with(&repo) || repo.starts_with(&dest) {
        return Err("o destino não pode ficar dentro da própria pasta de backup".into());
    }
    Ok(())
}

/// Deixa `<folder>/Skill Backup` igual aos espelhos do repositório. Devolve quantos
/// arquivos mudaram (com `apply` falso, quantos mudariam).
pub fn copy(repo: &Path, folder: &Path, roots: &[String], apply: bool) -> Result<usize, String> {
    check(repo, folder)?;
    let dest = folder.join(SUBDIR);
    let filter = [".DS_Store".to_string()];
    let mut roots = roots.to_vec();
    roots.sort();
    roots.dedup();
    let mut total = 0;
    for root in &roots {
        let src = repo.join(root);
        let fail = |e: std::io::Error| format!("{}: {e}", dest.join(root).display());
        // Espelho ausente ou vazio nunca apaga a cópia que já está no destino.
        if sync::scan(&src, &filter, &mut Vec::new()).map_err(fail)?.is_empty() {
            continue;
        }
        let plan = sync::plan_dir(&src, &dest.join(root), root, &filter, true, &mut Vec::new()).map_err(fail)?;
        total += plan.len();
        if apply {
            for change in &plan {
                sync::apply(change, &dest).map_err(fail)?;
            }
        }
    }
    Ok(total)
}
