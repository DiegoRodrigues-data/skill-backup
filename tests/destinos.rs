//! Destinos do backup: pasta de nuvem e servidor git (um repositório bare local).
use skill_backup::{cloud, remote};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Caminho real da pasta temporária. No Windows, tira o prefixo `\\?\`, que o git não aceita.
fn real(path: &Path) -> PathBuf {
    let real = fs::canonicalize(path).unwrap();
    PathBuf::from(real.to_string_lossy().trim_start_matches(r"\\?\"))
}

fn sandbox(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("skill-backup-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    real(&root)
}

fn write(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn roots() -> Vec<String> {
    vec!["claude-home".into(), "claude-extra".into()]
}

#[test]
fn pasta_de_nuvem_espelha_sem_tocar_no_resto() {
    let root = sandbox("nuvem");
    let (repo, drive) = (root.join("repo"), root.join("Dropbox"));
    write(repo.join("claude-home/skills/x/SKILL.md"), "v1");
    write(repo.join("claude-home/settings.json"), "{}");
    write(repo.join("outro.txt"), "não vai");
    write(drive.join("fotos/a.jpg"), "minha");

    assert_eq!(cloud::copy(&repo, &drive, &roots(), false), Ok(2));
    assert!(!drive.join(cloud::SUBDIR).exists(), "simulação não grava");
    assert_eq!(cloud::copy(&repo, &drive, &roots(), true), Ok(2));
    assert_eq!(cloud::copy(&repo, &drive, &roots(), true), Ok(0));
    fs::remove_file(repo.join("claude-home/settings.json")).unwrap();
    assert_eq!(cloud::copy(&repo, &drive, &roots(), true), Ok(1));

    let copy = drive.join(cloud::SUBDIR);
    assert!(!copy.join("claude-home/settings.json").exists() && !copy.join("outro.txt").exists());
    assert!(drive.join("fotos/a.jpg").exists());

    // repositório vazio (pasta trocada, disco desmontado) não apaga a cópia
    fs::remove_dir_all(repo.join("claude-home")).unwrap();
    assert_eq!(cloud::copy(&repo, &drive, &roots(), true), Ok(0));
    assert!(copy.join("claude-home/skills/x/SKILL.md").exists());

    assert!(cloud::copy(&repo, &root.join("desmontado"), &roots(), true).is_err());
    assert!(!root.join("desmontado").exists());
    assert!(cloud::check(&repo, &repo).is_err());
    assert!(cloud::check(&copy, &drive).is_err(), "a cópia não pode ser origem e destino");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn acha_as_pastas_de_nuvem() {
    let home = sandbox("detecta");
    fs::create_dir_all(home.join("Dropbox")).unwrap();
    fs::create_dir_all(home.join("Google Drive/Meu Drive")).unwrap();
    let names: Vec<String> = cloud::detect(&home).into_iter().filter(|f| f.path.starts_with(&home)).map(|f| f.name).collect();
    assert_eq!(names, ["Dropbox", "Google Drive"]);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn envia_so_os_espelhos_e_baixa_de_volta() {
    let root = sandbox("git");
    let (repo, server) = (root.join("repo"), root.join("servidor.git"));
    fs::create_dir_all(&server).unwrap();
    git(&server, &["init", "--bare", "-b", "main"]);
    write(repo.join("claude-home/settings.json"), "{}");
    write(repo.join("claude-home/linhas.sh"), "a\nb\r\nc\n");
    write(repo.join("rascunho.txt"), "pessoal");

    assert!(remote::send(&repo, &roots()).is_err(), "sem remoto não envia");
    for bad in ["https://eu:tok@github.com/a/b.git", "--upload-pack=x", "ext::sh", "https://a b"] {
        assert!(remote::set_url(&repo, bad).is_err(), "{bad}");
    }
    assert!(!repo.join(".git").exists(), "endereço recusado não cria nada");

    let path = server.to_string_lossy().replace('\\', "/");
    let url = format!("file:///{}", path.trim_start_matches('/'));
    assert_eq!(remote::set_url(&repo, &url), Ok(None));
    git(&repo, &["config", "user.name", "teste"]);
    git(&repo, &["config", "user.email", "teste@example.com"]);
    git(&repo, &["add", "rascunho.txt"]);

    let text = remote::send(&repo, &roots()).unwrap();
    assert!(text.contains("commit criado"), "{text}");
    assert_eq!(git(&server, &["ls-tree", "-r", "--name-only", "main"]), "claude-home/linhas.sh\nclaude-home/settings.json");
    assert_eq!(git(&repo, &["status", "--porcelain"]), "A  rascunho.txt", "o stage do usuário fica como estava");
    assert!(remote::send(&repo, &roots()).unwrap().contains("nada novo"));

    // outra máquina envia; esta baixa
    let other = root.join("outra");
    remote::clone(&url, &other).unwrap();
    assert!(remote::clone(&url, &other).is_err(), "não clona por cima");
    assert_eq!(git(&other, &["config", "--local", "core.autocrlf"]), "false");
    assert_eq!(fs::read_to_string(other.join("claude-home/linhas.sh")).unwrap(), "a\nb\r\nc\n", "byte a byte");
    write(other.join("claude-home/CLAUDE.md"), "novo");
    git(&other, &["add", "."]);
    git(&other, &["-c", "user.name=b", "-c", "user.email=b@example.com", "commit", "-qm", "b"]);
    git(&other, &["push", "-q"]);
    write(repo.join("claude-home/settings.json"), "{\"a\":1}");
    assert!(remote::send(&repo, &roots()).is_err(), "nunca força o push");
    git(&repo, &["reset", "-q", "--hard", "HEAD~1"]);
    remote::fetch(&repo).unwrap();
    assert!(repo.join("claude-home/CLAUDE.md").exists());
    let info = remote::info(&repo);
    assert_eq!((info.ahead, info.behind, info.tracked), (0, 0, true));
    fs::remove_dir_all(root).unwrap();
}
