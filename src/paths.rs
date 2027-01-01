use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Home do usuário. `SKILL_BACKUP_HOME` tem prioridade (testes e uso avançado).
pub fn home_dir() -> Option<PathBuf> {
    let native = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    ["SKILL_BACKUP_HOME", native, "HOME"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Nome que o Claude Code dá à pasta de um projeto: não-alfanuméricos viram '-'.
pub fn encode(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Expande "~/x" para dentro do home informado.
pub fn expand(p: &str, home: &Path) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if p == "~" => home.to_path_buf(),
        None => PathBuf::from(p),
    }
}

/// Caminho relativo sem "..", sem raiz e sem unidade: seguro para juntar a uma base.
pub fn safe_rel(p: &str) -> bool {
    !p.is_empty()
        && !p.contains('\\')
        && Path::new(p).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Glob simples: `*` (qualquer sequência) e `?` (um caractere).
pub fn glob(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// O comando existe no PATH?
pub fn which(cmd: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    let exts: &[&str] = if cfg!(windows) { &["", ".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(&path).any(|d| exts.iter().any(|e| d.join(format!("{cmd}{e}")).is_file()))
}

/// Carimbo AAAAMMDD-HHMMSSZ (UTC), para nomear a cópia de segurança.
pub fn stamp_utc() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codifica_home() {
        assert_eq!(encode("/Users/ana"), "-Users-ana");
        assert_eq!(encode("C:\\Users\\x"), "C--Users-x");
    }

    #[test]
    fn glob_basico() {
        assert!(glob("*.sh", "DCR_statusline.sh"));
        assert!(glob("@HOME-Downloads-*", "@HOME-Downloads-A"));
        assert!(!glob("@HOME-Downloads-*", "@HOME-Dropbox-Downloads-A"));
        assert!(glob(".trash", ".trash"));
        assert!(glob("a?c*", "abcdef"));
        assert!(!glob("*.pyc", "gerar.py"));
    }

    #[test]
    fn caminho_seguro() {
        assert!(safe_rel("plugins/installed_plugins.json"));
        assert!(!safe_rel("../x"));
        assert!(!safe_rel("/etc/passwd"));
        assert!(!safe_rel("a/../../b"));
        assert!(!safe_rel(""));
    }

    #[test]
    fn carimbo_tem_formato() {
        let s = stamp_utc();
        assert_eq!(s.len(), 16);
        assert!(s.ends_with('Z'));
    }
}
