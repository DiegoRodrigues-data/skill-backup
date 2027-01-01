use skill_backup::adapter::{self, Adapter};
use skill_backup::engine::{self, Ctx, Plan};
use skill_backup::paths;
use skill_backup::{cloud, remote, repo, settings};
use skill_backup::sync::Kind;
use std::path::PathBuf;
use std::time::Instant;

const HELP: &str = "\
Skill Backup — backup e restauração das configurações de ferramentas de IA

Uso: skill-backup <comando> [opções]

Comandos:
  status     mostra o que mudou nesta máquina desde o último backup
  backup     copia as configurações para o repositório (e faz git add)
  restore    aplica o repositório nesta máquina (com cópia de segurança)
  send       envia o repositório aos destinos: pastas (Dropbox, Drive…) e servidor git
  doctor     lista as ferramentas suportadas e o que foi encontrado

Opções:
  --repo <pasta>   repositório de dados (padrão: $SKILL_BACKUP_REPO, ou a pasta atual e acima)
  --tool <id>      só uma ferramenta (ex.: claude)
  -n, --dry-run    mostra o que seria feito, sem alterar nada
  -v, --verbose    lista todos os arquivos (o padrão corta listas longas)
  --no-git         não roda git add depois do backup
  -h, --help       esta ajuda
  -V, --version    versão

Os destinos são escolhidos na janela. Só `send` faz commit (apenas das pastas de backup)
e push; `backup` para no git add.";

const MAX_LINES: usize = 30;

#[derive(Default)]
struct Args {
    command: String,
    repo: Option<PathBuf>,
    tool: Option<String>,
    dry_run: bool,
    verbose: bool,
    no_git: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" | "help" => args.command = "help".into(),
            "-V" | "--version" => args.command = "version".into(),
            "-n" | "--dry-run" => args.dry_run = true,
            "-v" | "--verbose" => args.verbose = true,
            "--no-git" => args.no_git = true,
            "--repo" => args.repo = Some(it.next().ok_or("--repo precisa de uma pasta")?.into()),
            "--tool" => args.tool = Some(it.next().ok_or("--tool precisa de um id")?),
            s if s.starts_with('-') => return Err(format!("opção desconhecida: {s} (veja skill-backup --help)")),
            s if args.command.is_empty() => args.command = s.to_string(),
            s => return Err(format!("argumento inesperado: {s}")),
        }
    }
    Ok(args)
}

fn print_plan(title: &str, plan: &Plan, verbose: bool) {
    println!("\n{title}");
    let limit = if verbose { usize::MAX } else { MAX_LINES };
    for c in plan.changes.iter().take(limit) {
        let mark = match c.kind {
            Kind::New => '+',
            Kind::Changed => '~',
            Kind::Removed => '-',
        };
        println!("  {mark} {}", c.show);
    }
    if plan.changes.len() > limit {
        println!("  … e mais {} (use -v para ver tudo)", plan.changes.len() - limit);
    }
    let count = |k: Kind| plan.changes.iter().filter(|c| c.kind == k).count();
    if plan.changes.is_empty() {
        println!("  nada a fazer");
    } else {
        let (n, m, r) = (count(Kind::New), count(Kind::Changed), count(Kind::Removed));
        println!("  {} alteração(ões): {n} nova(s), {m} modificada(s), {r} removida(s)", n + m + r);
    }
    for note in &plan.notes {
        println!("  · {note}");
    }
    for w in &plan.warnings {
        println!("  AVISO: {w}");
    }
}

fn title(ad: &Adapter, arrow: &str) -> String {
    format!("{}  ({} {arrow} {})", ad.name, ad.home, ad.mirror)
}

/// `status` e `backup` compartilham o plano; só o backup (sem -n) aplica.
fn backup(adapters: &[Adapter], ctx: &Ctx, args: &Args, apply: bool) -> Result<(), String> {
    let (mut total, mut staged) = (0, Vec::new());
    for ad in adapters.iter().filter(|a| ctx.detected(a)) {
        let plan = engine::plan_backup(ad, ctx)?;
        print_plan(&title(ad, "->"), &plan, args.verbose);
        total += plan.changes.len();
        if apply {
            engine::apply(&plan, &ctx.repo)?;
            staged.extend(repo::mirror_roots(ad));
        }
    }
    println!();
    if !apply {
        if total > 0 && args.command == "status" {
            println!("Rode `skill-backup backup` para levar essas alterações ao repositório.");
        }
        return Ok(());
    }
    if !args.no_git && repo::git_add(&ctx.repo, &staged) {
        println!("git add feito. Revise e finalize você mesmo:");
        println!("    git -C \"{}\" status", ctx.repo.display());
    } else {
        println!("Espelhos atualizados em {} (git add não executado).", ctx.repo.display());
    }
    Ok(())
}

fn restore(adapters: &[Adapter], ctx: &Ctx, args: &Args) -> Result<(), String> {
    let stamp = paths::stamp_utc();
    let mut found = false;
    for ad in adapters.iter().filter(|a| ctx.has_mirror(a)) {
        found = true;
        let plan = engine::plan_restore(ad, ctx, &stamp)?;
        print_plan(&title(ad, "<-"), &plan, args.verbose);
        if args.dry_run {
            continue;
        }
        // Restore nunca apaga; a raiz de limpeza é irrelevante aqui.
        engine::apply(&plan, &ctx.home)?;
        engine::fix_executables(ad, ctx)?;
        if let Some(safety) = plan.safety.filter(|s| s.is_dir()) {
            println!("  estado anterior salvo em: {}", safety.display());
        }
    }
    if !found {
        return Err(format!("nada para restaurar em {}. Rode o backup primeiro.", ctx.repo.display()));
    }
    println!("\nPlugins: o código não é versionado — reinstale com /plugin dentro do Claude Code.");
    Ok(())
}

fn send(adapters: &[Adapter], ctx: &Ctx, args: &Args) -> Result<(), String> {
    let roots: Vec<String> = adapters.iter().flat_map(repo::mirror_roots).collect();
    let folders = settings::load()?.folders;
    let has_remote = remote::info(&ctx.repo).url.is_some();
    if folders.is_empty() && !has_remote {
        return Err("nenhum destino configurado: escolha um na janela (skill-backup-gui)".into());
    }
    let mut failed = 0;
    for f in &folders {
        match cloud::copy(&ctx.repo, f, &roots, !args.dry_run) {
            Ok(n) => println!("{}: {n} arquivo(s)", f.display()),
            Err(e) => {
                failed += 1;
                eprintln!("{}: {e}", f.display());
            }
        }
    }
    if has_remote && !args.no_git && !args.dry_run {
        match remote::send(&ctx.repo, &roots) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                failed += 1;
                eprintln!("{e}");
            }
        }
    }
    if failed > 0 { Err(format!("{failed} destino(s) falharam")) } else { Ok(()) }
}

fn doctor(adapters: &[Adapter], ctx: &Ctx) {
    println!("home        : {}", ctx.home.display());
    println!("repositório : {}", ctx.repo.display());
    for ad in adapters {
        let here = if ctx.detected(ad) { "encontrada" } else { "não encontrada" };
        let saved = if ctx.has_mirror(ad) { "com backup" } else { "sem backup" };
        println!("\n{} [{}]\n  {} — {here}; {} — {saved}", ad.name, ad.id, ad.home, ad.mirror);
        for r in ad.requires.iter().filter(|r| r.os.as_deref().is_none_or(|os| os == std::env::consts::OS)) {
            let state = if paths::which(&r.command) { "ok" } else { "FALTANDO" };
            println!("  depende de {}: {state}", r.command);
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    match args.command.as_str() {
        "" | "help" => return Ok(println!("{HELP}")),
        "version" => return Ok(println!("skill-backup {}", env!("CARGO_PKG_VERSION"))),
        "status" | "backup" | "restore" | "doctor" | "send" => {}
        other => return Err(format!("comando desconhecido: {other} (veja skill-backup --help)")),
    }
    let started = Instant::now();
    let home = paths::home_dir().ok_or("não consegui descobrir a pasta do usuário (HOME)")?;
    let ctx = Ctx { home, repo: repo::find(args.repo.clone())? };
    let mut adapters = adapter::load(&ctx.repo)?;
    if let Some(id) = &args.tool {
        adapters.retain(|a| &a.id == id);
        if adapters.is_empty() {
            return Err(format!("ferramenta desconhecida: {id} (veja skill-backup doctor)"));
        }
    }
    match args.command.as_str() {
        "status" => backup(&adapters, &ctx, &args, false)?,
        "backup" => backup(&adapters, &ctx, &args, !args.dry_run)?,
        "restore" => restore(&adapters, &ctx, &args)?,
        "send" => send(&adapters, &ctx, &args)?,
        _ => doctor(&adapters, &ctx),
    }
    if args.dry_run {
        println!("(simulação: nada foi alterado)");
    }
    println!("concluído em {} ms", started.elapsed().as_millis());
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("erro: {e}");
        std::process::exit(1);
    }
}
