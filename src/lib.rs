//! Núcleo do Skill Backup: toda a lógica fica aqui; o CLI (main.rs) só lê argumentos e imprime.
pub mod adapter;
pub mod cloud;
pub mod diff;
pub mod engine;
pub mod inventory;
pub mod json;
pub mod paths;
pub mod remote;
pub mod repo;
pub mod settings;
pub mod sync;

/// Abre um endereço no navegador padrão.
pub fn open_url(url: &str) -> Result<(), String> {
    let (program, args): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("/usr/bin/open", &[])
    } else if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let status = repo::quiet(program).args(args).arg(url).status();
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err(format!("não consegui abrir o navegador: {url}")),
    }
}
