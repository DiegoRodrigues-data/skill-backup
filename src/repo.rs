//! Onde fica o repositório de dados, e o `git add` depois do backup.
use crate::adapter::Adapter;
use crate::paths::home_dir;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Um repositório de dados tem `skill-backup.toml` ou a pasta de espelho do Claude.
pub fn is_data_repo(dir: &Path) -> bool {
    dir.join("skill-backup.toml").is_file() || dir.join("claude-home").is_dir()
}

/// Arquivo onde a janela guarda o repositório escolhido.
pub fn config_file() -> Option<PathBuf> {
    let home = home_dir()?;
    let base = if std::env::var_os("SKILL_BACKUP_HOME").is_some() {
        home.join(".config")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData/Roaming"))
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support")
    } else {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"))
    };
    Some(base.join("skill-backup").join("repo.txt"))
}

pub fn saved() -> Option<PathBuf> {
    let text = std::fs::read_to_string(config_file()?).ok()?;
    let path = PathBuf::from(text.trim());
    path.is_dir().then_some(path)
}

pub fn save(repo: &Path) -> Result<(), String> {
    let file = config_file().ok_or("não consegui descobrir a pasta do usuário")?;
    let write = || {
        std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")))?;
        std::fs::write(&file, repo.to_string_lossy().as_bytes())
    };
    write().map_err(|e| format!("{}: {e}", file.display()))
}

/// Ordem: pasta informada, `SKILL_BACKUP_REPO`, pasta atual e acima, pasta do executável e acima,
/// e por fim a escolhida na janela.
pub fn find(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(p) = explicit.or_else(|| std::env::var_os("SKILL_BACKUP_REPO").map(PathBuf::from)) {
        return if p.is_dir() { Ok(p) } else { Err(format!("repositório não encontrado: {}", p.display())) };
    }
    let starts = [std::env::current_dir().ok(), std::env::current_exe().ok()];
    for start in starts.into_iter().flatten() {
        if let Some(found) = start.ancestors().find(|d| is_data_repo(d)) {
            return Ok(found.to_path_buf());
        }
    }
    saved().ok_or_else(|| {
        "não achei o repositório de dados. Rode dentro dele, use --repo <pasta> ou defina SKILL_BACKUP_REPO.".to_string()
    })
}

/// Pastas do repositório que um adaptador escreve (para o `git add`).
pub fn mirror_roots(ad: &Adapter) -> Vec<String> {
    let mut roots = vec![ad.mirror.clone()];
    roots.extend(ad.json.iter().filter_map(|j| j.mirror.split('/').next().map(String::from)));
    roots
}

/// `git add -A` só nas pastas de espelho. Nunca faz commit. `false` se não rodou.
pub fn git_add(repo: &Path, roots: &[String]) -> bool {
    let mut existing: Vec<&String> = roots.iter().filter(|p| repo.join(p).exists()).collect();
    existing.sort();
    existing.dedup();
    if existing.is_empty() || !repo.join(".git").exists() {
        return false;
    }
    git(repo)
        .args(["add", "-A", "--"])
        .args(existing)
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Comando que não pisca um console no Windows quando chamado pela janela.
pub(crate) fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

pub(crate) fn git(repo: &Path) -> Command {
    let mut cmd = quiet("git");
    // O Git do Windows converte quebras de linha por padrão; o backup precisa ser byte a byte.
    cmd.args(["-c", "core.autocrlf=false"]);
    cmd.arg("-C").arg(repo).stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

pub struct GitInfo {
    /// Data do último commit que mexeu nos espelhos ("31/12/2026 21:42"), se houver.
    pub last_commit: Option<String>,
    /// Arquivos dos espelhos ainda sem commit.
    pub uncommitted: usize,
}

/// `None` quando a pasta não é um repositório git (ou o git não está instalado).
pub fn git_info(repo: &Path, roots: &[String]) -> Option<GitInfo> {
    if !repo.join(".git").exists() {
        return None;
    }
    let run = |args: &[&str]| {
        let out = git(repo).args(args).arg("--").args(roots).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let status = run(&["status", "--porcelain", "-uall"])?;
    let last = run(&["log", "-1", "--format=%cd", "--date=format:%d/%m/%Y %H:%M"]).unwrap_or_default();
    Some(GitInfo {
        last_commit: Some(last.trim().to_string()).filter(|s| !s.is_empty()),
        uncommitted: status.lines().count(),
    })
}
