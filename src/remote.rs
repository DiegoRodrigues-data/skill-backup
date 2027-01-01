//! Repositório remoto (GitHub, GitLab, Gitea…) pelo git do sistema. O app não guarda senha
//! nem token: o GitHub usa o login do `gh`, os demais o credencial já configurado no git.
use crate::paths::stamp_utc;
use crate::repo;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

/// Aberto pelo Finder/Explorer, o app não herda o PATH do terminal: procura também nos
/// lugares habituais.
pub fn gh_path() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "gh.exe" } else { "gh" };
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    dirs.extend(crate::paths::home_dir().map(|h| h.join(".local/bin")));
    dirs.extend(std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("GitHub CLI")));
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

fn gh() -> Result<Command, String> {
    let path = gh_path().ok_or("o GitHub CLI (gh) não está instalado — baixe em https://cli.github.com")?;
    let mut cmd = repo::quiet(path);
    cmd.stdin(Stdio::null()).env("GH_PROMPT_DISABLED", "1");
    Ok(cmd)
}

fn run(mut cmd: Command, what: &str) -> Result<String, String> {
    let out = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| format!("{what}: {e}"))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let lines: Vec<&str> = err.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    Err(format!("{what}: {}", hide_credentials(&lines[lines.len().saturating_sub(3)..].join(" "))))
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = repo::git(dir);
    // Sem terminal para digitar senha: melhor falhar com mensagem do que travar.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    if let Some(gh) = gh_path() {
        let gh = gh.to_string_lossy().replace('\\', "/");
        cmd.arg("-c").arg(format!("credential.https://github.com.helper=!\"{gh}\" auth git-credential"));
    }
    cmd.args(args);
    run(cmd, &format!("git {}", args.first().unwrap_or(&"")))
}

/// Tira "usuario:senha@" de qualquer URL do texto antes de mostrar.
pub fn hide_credentials(text: &str) -> String {
    text.split(' ')
        .map(|word| match word.split_once("://") {
            Some((scheme, rest)) => {
                let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
                let host = host.rsplit('@').next().unwrap_or(host);
                let slash = if rest.contains('/') { "/" } else { "" };
                format!("{scheme}://{host}{slash}{path}")
            }
            None => word.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    /// O repositório local usa git.
    pub git: bool,
    /// Endereço do remoto, sem credenciais.
    pub url: Option<String>,
    /// Commits locais ainda não enviados e commits remotos ainda não baixados
    /// (segundo a última comunicação com o servidor).
    pub ahead: usize,
    pub behind: usize,
    /// O ramo atual já foi enviado alguma vez.
    pub tracked: bool,
}

pub fn info(dir: &Path) -> Info {
    if !dir.join(".git").exists() {
        return Info::default();
    }
    let counts = git(dir, &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]).ok();
    let mut numbers = counts.iter().flat_map(|c| c.split_whitespace()).filter_map(|n| n.parse().ok());
    Info {
        git: true,
        url: git(dir, &["remote", "get-url", "origin"]).ok().map(|u| hide_credentials(&u)),
        ahead: numbers.next().unwrap_or(0),
        behind: numbers.next().unwrap_or(0),
        tracked: counts.is_some(),
    }
}

/// Conta do GitHub configurada no `gh` (não consulta a rede).
pub fn account() -> Option<String> {
    let mut cmd = gh().ok()?;
    cmd.args(["config", "get", "-h", "github.com", "user"]);
    run(cmd, "gh").ok().filter(|u| !u.is_empty())
}

fn ensure_git(dir: &Path) -> Result<(), String> {
    if !dir.join(".git").exists() {
        git(dir, &["init", "-b", "main"])?;
        // Gravado também no repositório, para quem usar o git à mão.
        git(dir, &["config", "core.autocrlf", "false"])?;
    }
    Ok(())
}

fn check_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    let scheme_ok = ["https://", "ssh://", "file://"].iter().any(|s| url.starts_with(s));
    let scp_like = url.starts_with("git@") && url.contains(':');
    if !(scheme_ok || scp_like) || url.contains(char::is_whitespace) {
        return Err("endereço inválido: use https://servidor/conta/repositorio.git ou git@servidor:conta/repositorio.git".into());
    }
    if url.starts_with("https://") && hide_credentials(url) != url {
        return Err("não coloque usuário, senha ou token no endereço: ele ficaria gravado em texto puro".into());
    }
    Ok(())
}

/// Define o endereço do remoto `origin`. Devolve o endereço anterior, se mudou.
pub fn set_url(dir: &Path, url: &str) -> Result<Option<String>, String> {
    let url = url.trim();
    check_url(url)?;
    ensure_git(dir)?;
    match git(dir, &["remote", "get-url", "origin"]) {
        Ok(old) if old == url => Ok(None),
        Ok(old) => git(dir, &["remote", "set-url", "origin", url]).map(|_| Some(hide_credentials(&old))),
        Err(_) => git(dir, &["remote", "add", "origin", url]).map(|_| None),
    }
}

/// Máquina nova: baixa um repositório de backup que já existe para uma pasta ainda vazia.
pub fn clone(url: &str, dest: &Path) -> Result<(), String> {
    check_url(url)?;
    if std::fs::read_dir(dest).is_ok_and(|mut d| d.next().is_some()) {
        return Err(format!("a pasta já existe e não está vazia: {}", dest.display()));
    }
    let parent = dest.parent().ok_or("pasta inválida")?;
    git(parent, &["clone", "-c", "core.autocrlf=false", "--", url.trim(), &dest.to_string_lossy()]).map(|_| ())
}

/// Nome do repositório a partir de "nome", "conta/nome" ou do endereço no GitHub.
fn github_name(text: &str) -> Result<String, String> {
    let text = text.trim().trim_end_matches('/');
    let text = ["https://github.com/", "git@github.com:", "ssh://git@github.com/"]
        .iter()
        .find_map(|p| text.strip_prefix(p))
        .unwrap_or(text);
    let name = text.strip_suffix(".git").unwrap_or(text);
    let ok = |part: &str| {
        !part.is_empty() && !part.starts_with(['-', '.']) && part.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if name.split('/').count() > 2 || !name.split('/').all(ok) {
        return Err("nome inválido: use só letras, números, '-', '_' e '.' (ou conta/nome)".into());
    }
    Ok(name.to_string())
}

/// Endereço e se está vazio; `None` quando o repositório não existe. Falha de rede ou de
/// login é erro, para nunca ser confundida com "não existe".
fn find_private(name: &str) -> Result<Option<(String, bool)>, String> {
    let mut cmd = gh()?;
    cmd.args(["repo", "view", name, "--json", "url,visibility,isEmpty", "--jq", r#""\(.visibility) \(.isEmpty) \(.url)""#]);
    let out = match run(cmd, "gh repo view") {
        Ok(out) => out,
        Err(e) if e.contains("Could not resolve to a Repository") => return Ok(None),
        Err(e) => return Err(e),
    };
    match out.splitn(3, ' ').collect::<Vec<_>>()[..] {
        ["PUBLIC", ..] => Err(format!("{name} já existe e é PÚBLICO: torne-o privado ou escolha outro nome")),
        [_, empty, url] => Ok(Some((format!("{url}.git"), empty == "true"))),
        _ => Err("resposta inesperada do gh".into()),
    }
}

/// Liga `dir` ao repositório da conta do GitHub, criando-o como privado se não existir.
/// Com `dir` ainda vazia (máquina nova), baixa o que o repositório já tiver. Não envia nada.
pub fn connect_github(dir: &Path, name: &str) -> Result<String, String> {
    let name = github_name(name)?;
    let (url, empty, created) = match find_private(&name)? {
        Some((url, empty)) => (url, empty, false),
        None => {
            let mut cmd = gh()?;
            cmd.args(["repo", "create", &name, "--private"]);
            (format!("{}.git", run(cmd, "gh repo create")?), true, true)
        }
    };
    let fresh = std::fs::read_dir(dir).map_or(true, |mut d| d.next().is_none());
    if fresh && !empty {
        clone(&url, dir)?;
        return Ok(format!("Backup baixado de {url}."));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    ensure_git(dir)?;
    // Um repositório de outro assunto, ou de um backup sem relação com este, não serve.
    if !empty {
        git(dir, &["fetch", &url, "HEAD"])?;
        git(dir, &["merge-base", "HEAD", "FETCH_HEAD"])
            .map_err(|_| format!("{name} já existe e tem outro conteúdo, sem relação com esta pasta: escolha outro nome"))?;
    }
    let old = set_url(dir, &url)?;
    let what = if created { "Repositório privado criado e conectado" } else { "Repositório privado conectado" };
    let old = old.map_or(String::new(), |o| format!(" O servidor anterior era {o}."));
    Ok(format!("{what}: {url}.{old} Use ENVIAR AGORA para enviar."))
}

/// `Some(true)` se o repositório é público; `None` quando não dá para saber.
fn is_public(url: &str) -> Option<bool> {
    if !url.contains("github.com") {
        return None;
    }
    let mut cmd = gh().ok()?;
    cmd.args(["repo", "view", url, "--json", "visibility", "--jq", ".visibility"]);
    run(cmd, "gh").ok().map(|v| v == "PUBLIC")
}

/// Commit só das pastas de espelho e push do ramo atual. O resto do repositório, mesmo
/// que já esteja no stage, não entra no commit.
pub fn send(dir: &Path, roots: &[String]) -> Result<String, String> {
    let url = git(dir, &["remote", "get-url", "origin"]).map_err(|_| "nenhum repositório remoto conectado")?;
    let public = is_public(&url);
    if public == Some(true) {
        return Err("o repositório remoto é PÚBLICO: suas memórias e configurações ficariam visíveis. Torne-o privado antes de enviar".into());
    }
    let mut paths: Vec<&str> = roots.iter().map(String::as_str).filter(|r| dir.join(r).exists()).collect();
    paths.sort();
    paths.dedup();
    let mut commit = "nada novo para o commit";
    if !paths.is_empty() {
        git(dir, &[&["add", "-A", "--"], &paths[..]].concat())?;
        if !git(dir, &[&["status", "--porcelain", "--"], &paths[..]].concat())?.is_empty() {
            let message = format!("backup: {}", stamp_utc());
            git(dir, &[&["commit", "-m", &message, "--"], &paths[..]].concat())?;
            commit = "commit criado";
        }
    }
    git(dir, &["push", "-u", "origin", "HEAD"]).map_err(|e| match e.contains("rejected") || e.contains("fetch first") {
        true => "o servidor tem mudanças que não estão aqui: baixe antes de enviar".to_string(),
        false => e,
    })?;
    let note = if public.is_none() { " Não consegui confirmar se ele é privado: confira." } else { "" };
    Ok(format!("Enviado para {} ({commit}).{note}", hide_credentials(&url)))
}

/// Baixa os commits do servidor, só se não houver divergência.
pub fn fetch(dir: &Path) -> Result<String, String> {
    // Com o ramo explícito, funciona também antes do primeiro envio.
    let branch = git(dir, &["symbolic-ref", "--short", "HEAD"])?;
    git(dir, &["pull", "--ff-only", "origin", &branch])
        .map(|out| if out.contains("up to date") { "O repositório já estava atualizado.".into() } else { "Novidades baixadas do servidor.".into() })
}

/// O `gh` do login em andamento, para poder cancelá-lo.
static LOGIN: Mutex<Option<Child>> = Mutex::new(None);

/// Interrompe o login em andamento, se houver.
pub fn cancel_login() {
    if let Some(child) = LOGIN.lock().ok().as_mut().and_then(|slot| slot.as_mut()) {
        let _ = child.kill();
    }
}

/// Login do GitHub pelo navegador. `on_code` recebe o código de uso único a digitar na página.
pub fn login(on_code: impl Fn(&str)) -> Result<(), String> {
    let mut cmd = gh()?;
    cmd.args(["auth", "login", "--hostname", "github.com", "--git-protocol", "https", "--web", "--skip-ssh-key"]);
    let mut child = cmd.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("gh: {e}"))?;
    let stderr = child.stderr.take().ok_or("gh sem saída")?;
    *LOGIN.lock().map_err(|e| e.to_string())? = Some(child);
    let mut last = String::new();
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        if let Some(code) = one_time_code(&line) {
            on_code(code);
        }
        if !line.trim().is_empty() {
            last = line;
        }
    }
    let child = LOGIN.lock().map_err(|e| e.to_string())?.take();
    match child.map(|mut c| c.wait()) {
        Some(Ok(s)) if s.success() => Ok(()),
        _ if last.contains("github.com/login") => Err("login no GitHub cancelado".into()),
        _ => Err(format!("login no GitHub não concluído: {last}")),
    }
}

/// Código no formato XXXX-XXXX.
fn one_time_code(line: &str) -> Option<&str> {
    line.split(|c: char| c.is_whitespace() || "()".contains(c)).find(|w| {
        w.len() == 9 && w.as_bytes()[4] == b'-' && w.bytes().enumerate().all(|(i, b)| i == 4 || b.is_ascii_uppercase() || b.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credenciais_nunca_aparecem() {
        assert_eq!(hide_credentials("https://eu:tok@github.com/a/b.git"), "https://github.com/a/b.git");
        assert_eq!(hide_credentials("erro em https://t@h.com/x fim"), "erro em https://h.com/x fim");
        assert_eq!(hide_credentials("git@github.com:a/b.git"), "git@github.com:a/b.git");
    }

    #[test]
    fn nome_do_repositorio_no_github() {
        assert_eq!(github_name(" https://github.com/eu/dados.git ").unwrap(), "eu/dados");
        assert_eq!(github_name("dados").unwrap(), "dados");
        for bad in ["", "-x", "a/b/c", "a b", "https://gitlab.com/a/b", "/x"] {
            assert!(github_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn acha_o_codigo_de_login() {
        assert_eq!(one_time_code("! First copy your one-time code: AB12-CD34"), Some("AB12-CD34"));
        assert_eq!(one_time_code("! One-time code (AB12-CD34) copied to clipboard"), Some("AB12-CD34"));
        assert_eq!(one_time_code("Open this URL to continue"), None);
    }
}
