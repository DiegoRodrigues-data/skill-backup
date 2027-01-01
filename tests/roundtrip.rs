//! Testes de ponta a ponta com home e repositório temporários.
use skill_backup::adapter::{self, Adapter};
use skill_backup::engine::{self, Ctx};
use skill_backup::inventory::{self, Category, Status};
use skill_backup::paths::encode;
use skill_backup::sync::Kind;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// Caminho real da pasta temporária. No Windows, tira o prefixo `\\?\`, que o git não aceita.
fn real(path: &Path) -> PathBuf {
    let real = fs::canonicalize(path).unwrap();
    PathBuf::from(real.to_string_lossy().trim_start_matches(r"\\?\"))
}

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("skill-backup-test-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Sandbox { root: real(&root) }
    }
    fn ctx(&self, user: &str) -> Ctx {
        let (home, repo) = (self.root.join(user), self.root.join("repo"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&repo).unwrap();
        Ctx { home, repo }
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn claude(ctx: &Ctx) -> Adapter {
    adapter::load(&ctx.repo).unwrap().into_iter().find(|a| a.id == "claude").unwrap()
}

fn backup(ctx: &Ctx) -> engine::Plan {
    let plan = engine::plan_backup(&claude(ctx), ctx).unwrap();
    engine::apply(&plan, &ctx.repo).unwrap();
    plan
}

fn restore(ctx: &Ctx, stamp: &str) -> engine::Plan {
    let ad = claude(ctx);
    let plan = engine::plan_restore(&ad, ctx, stamp).unwrap();
    engine::apply(&plan, &ctx.home).unwrap();
    engine::fix_executables(&ad, ctx).unwrap();
    plan
}

/// Um ~/.claude com o que deve e o que não deve entrar no backup.
fn seed(ctx: &Ctx) {
    let c = ctx.home.join(".claude");
    let enc = encode(&ctx.home.to_string_lossy());
    write(&c.join("settings.json"), "{\"a\":1}\n");
    write(&c.join("DCR_statusline.sh"), "#!/bin/sh\n");
    write(&c.join("plugins/installed_plugins.json"), "{}\n");
    write(&c.join("skills/DCR-x/SKILL.md"), "skill x\n");
    write(&c.join("skills/DCR-x/scripts/gerar.py"), "print(1)\n");
    write(&c.join(format!("projects/{enc}-Dropbox-App/memory/MEMORY.md")), "memoria\n");
    write(&c.join(format!("projects/{enc}/memory/raiz.md")), "home\n");
    // nada disto pode entrar:
    write(&c.join(".credentials.json"), "segredo\n");
    write(&c.join("history.jsonl"), "{}\n");
    write(&c.join("plugins/cache/x.js"), "codigo\n");
    write(&c.join("skills/synced/conta/SKILL.md"), "da conta\n");
    write(&c.join("skills/.trash/velha/SKILL.md"), "apagada\n");
    write(&c.join("skills/DCR-x/scripts/__pycache__/gerar.cpython-313.pyc"), "bin\n");
    write(&c.join("skills/DCR-x/.DS_Store"), "finder\n");
    write(&c.join(format!("projects/{enc}-Dropbox-App/conversa.jsonl")), "{}\n");
    write(&c.join(format!("projects/{enc}-Downloads-A/memory/MEMORY.md")), "descartavel\n");
    fs::create_dir_all(c.join(format!("projects/{enc}-Vazio/memory"))).unwrap();
}

fn all_files(root: &Path) -> Vec<String> {
    skill_backup::sync::scan(root, &[], &mut Vec::new()).unwrap().into_keys().collect()
}

#[test]
fn backup_copia_so_a_allowlist() {
    let sb = Sandbox::new();
    let ctx = sb.ctx("ana");
    seed(&ctx);
    backup(&ctx);
    assert_eq!(
        all_files(&ctx.repo.join("claude-home")),
        [
            "DCR_statusline.sh",
            "plugins/installed_plugins.json",
            "projects/@HOME-Dropbox-App/memory/MEMORY.md",
            "projects/@HOME/memory/raiz.md",
            "settings.json",
            "skills/DCR-x/SKILL.md",
            "skills/DCR-x/scripts/gerar.py",
        ]
    );
}

#[test]
fn segundo_backup_nao_tem_o_que_fazer() {
    let sb = Sandbox::new();
    let ctx = sb.ctx("ana");
    seed(&ctx);
    assert!(!backup(&ctx).changes.is_empty());
    assert!(backup(&ctx).changes.is_empty());
}

#[test]
fn backup_espelha_mudancas_e_remocoes() {
    let sb = Sandbox::new();
    let ctx = sb.ctx("ana");
    seed(&ctx);
    backup(&ctx);
    let mirror = ctx.repo.join("claude-home");
    // lixo que já estava versionado no espelho sai no próximo backup
    write(&mirror.join("skills/.trash/velha/SKILL.md"), "apagada\n");
    write(&ctx.home.join(".claude/skills/DCR-x/SKILL.md"), "skill x v2\n");
    fs::remove_file(ctx.home.join(".claude/skills/DCR-x/scripts/gerar.py")).unwrap();
    // arquivo solto que some da origem continua no espelho (igual aos scripts)
    fs::remove_file(ctx.home.join(".claude/settings.json")).unwrap();

    let plan = backup(&ctx);
    let kinds: Vec<(Kind, &str)> = plan.changes.iter().map(|c| (c.kind, c.show.as_str())).collect();
    assert_eq!(
        kinds,
        [
            (Kind::Changed, "skills/DCR-x/SKILL.md"),
            (Kind::Removed, "skills/.trash/velha/SKILL.md"),
            (Kind::Removed, "skills/DCR-x/scripts/gerar.py"),
        ]
    );
    assert_eq!(read(&mirror.join("skills/DCR-x/SKILL.md")), "skill x v2\n");
    assert!(!mirror.join("skills/.trash").exists(), "pasta vazia deve ser limpa");
    assert!(!mirror.join("skills/DCR-x/scripts").exists());
    assert!(mirror.join("settings.json").exists());
}

#[test]
fn mcp_e_redigido_no_backup_e_mesclado_no_restore() {
    let sb = Sandbox::new();
    let ana = sb.ctx("ana");
    seed(&ana);
    write(
        &ana.home.join(".claude.json"),
        r#"{"userID":"abc","numStartups":1.50,"mcpServers":{
            "zeta":{"command":"npx","args":["--api-key","sk-123"],"env":{"API_TOKEN":"t-ana","REGION":"br"}},
            "alfa":{"type":"http","url":"https://x","headers":{"Authorization":"Bearer 1"}}}}"#,
    );
    let plan = backup(&ana);
    let saved = read(&ana.repo.join("claude-extra/mcp-servers.json"));
    assert!(!saved.contains("t-ana") && !saved.contains("Bearer 1"), "segredo vazou: {saved}");
    assert!(saved.contains("\"REGION\": \"br\""));
    assert!(saved.find("\"alfa\"").unwrap() < saved.find("\"zeta\"").unwrap(), "chaves ordenadas");
    assert!(!saved.contains("userID"), "só o bloco mcpServers sai de ~/.claude.json");
    assert!(plan.warnings.iter().any(|w| w.contains("zeta") && w.contains("args")), "{:?}", plan.warnings);

    // outra máquina: já tem o token de zeta e um servidor só dela
    let bia = sb.ctx("bia");
    write(
        &bia.home.join(".claude.json"),
        r#"{"userID":"bia","numStartups":2.50,"mcpServers":{"local":{"command":"x"},"zeta":{"env":{"API_TOKEN":"t-bia"}}}}"#,
    );
    let plan = restore(&bia, "S1");
    let merged: serde_json::Value = serde_json::from_str(&read(&bia.home.join(".claude.json"))).unwrap();
    assert_eq!(merged["userID"], "bia");
    assert_eq!(merged["mcpServers"]["zeta"]["env"]["API_TOKEN"], "t-bia");
    assert_eq!(merged["mcpServers"]["zeta"]["command"], "npx");
    assert_eq!(merged["mcpServers"]["local"]["command"], "x");
    assert_eq!(merged["mcpServers"]["alfa"]["headers"]["Authorization"], "<REDACTED>");
    assert!(read(&bia.home.join(".claude.json")).contains("2.50"), "números preservados como estavam");
    assert!(plan.warnings.iter().any(|w| w.contains("alfa") && !w.contains("zeta")), "{:?}", plan.warnings);
    assert!(read(&bia.home.join(".claude/backups/pre-restore-S1/claude.json")).contains("t-bia"));

    // de novo: nada muda, ~/.claude.json não é reescrito
    assert!(engine::plan_restore(&claude(&bia), &bia, "S2").unwrap().changes.is_empty());
}

#[test]
fn restore_em_outro_home_com_copia_de_seguranca() {
    let sb = Sandbox::new();
    let ana = sb.ctx("ana");
    seed(&ana);
    backup(&ana);
    // lixo e memória descartável que já estavam no espelho não são restaurados
    write(&ana.repo.join("claude-home/skills/.DS_Store"), "finder\n");
    write(&ana.repo.join("claude-home/projects/@HOME-Downloads-A/memory/MEMORY.md"), "x\n");

    let bia = sb.ctx("bia");
    let c = bia.home.join(".claude");
    write(&c.join("settings.json"), "{\"antigo\":true}\n");
    write(&c.join("skills/so-da-bia/SKILL.md"), "local\n");
    restore(&bia, "S1");

    let enc = encode(&bia.home.to_string_lossy());
    assert_eq!(read(&c.join("settings.json")), "{\"a\":1}\n");
    assert_eq!(read(&c.join(format!("projects/{enc}-Dropbox-App/memory/MEMORY.md"))), "memoria\n");
    assert_eq!(read(&c.join(format!("projects/{enc}/memory/raiz.md"))), "home\n");
    assert_eq!(read(&c.join("skills/so-da-bia/SKILL.md")), "local\n", "restore nunca apaga");
    assert!(!c.join("skills/.DS_Store").exists());
    assert!(!c.join(format!("projects/{enc}-Downloads-A")).exists());
    // só o que foi sobrescrito vai para a cópia de segurança
    assert_eq!(all_files(&c.join("backups/pre-restore-S1")), ["settings.json"]);
    assert_eq!(read(&c.join("backups/pre-restore-S1/settings.json")), "{\"antigo\":true}\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(c.join("DCR_statusline.sh")).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "statusline precisa ser executável");
    }
    // segundo restore: nada a fazer, nenhuma pasta de segurança nova
    assert!(restore(&bia, "S2").changes.is_empty());
    assert!(!c.join("backups/pre-restore-S2").exists());
}

#[test]
fn inventario_agrupa_em_modulos_com_a_situacao() {
    let sb = Sandbox::new();
    let ctx = sb.ctx("ana");
    seed(&ctx);
    let list = |ctx: &Ctx| {
        let ad = claude(ctx);
        let plan = ctx.detected(&ad).then(|| engine::plan_backup(&ad, ctx).unwrap());
        inventory::build(&ad, ctx, plan.as_ref()).unwrap()
    };
    assert!(list(&ctx).iter().all(|m| m.status == Status::New));
    backup(&ctx);
    write(&ctx.home.join(".claude/skills/DCR-x/SKILL.md"), "skill x v2\n");
    write(&ctx.home.join(".claude/skills/nova/SKILL.md"), "nova\n");
    write(&ctx.repo.join("claude-home/skills/so-no-repo/SKILL.md"), "antiga\n");
    write(&ctx.repo.join("claude-home/projects/@HOME-Downloads-A/memory/M.md"), "filtrada\n");

    let found = list(&ctx);
    let view: Vec<_> = found.iter().map(|m| (m.category, m.name.as_str(), m.files, m.synced, m.status)).collect();
    assert_eq!(
        view,
        [
            (Category::Skill, "DCR-x", 2, 1, Status::Changed),
            (Category::Skill, "nova", 1, 0, Status::New),
            (Category::Skill, "so-no-repo", 1, 0, Status::RepoOnly),
            (Category::Memory, "Dropbox-App", 1, 1, Status::Synced),
            (Category::Memory, "@HOME", 1, 1, Status::Synced),
            (Category::Plugin, "installed_plugins.json", 1, 1, Status::Synced),
            (Category::Config, "DCR_statusline.sh", 1, 1, Status::Synced),
            (Category::Config, "settings.json", 1, 1, Status::Synced),
        ]
    );
    assert!(found[0].contains("skills/DCR-x/SKILL.md") && !found[0].contains("skills/DCR-xy/SKILL.md"));

    // máquina nova, sem a ferramenta: tudo aparece como "só no repositório"
    let bia = sb.ctx("bia");
    assert!(list(&bia).iter().all(|m| m.status == Status::RepoOnly));
}

#[test]
fn adaptador_do_repositorio_substitui_o_embutido_e_e_validado() {
    let sb = Sandbox::new();
    let ctx = sb.ctx("ana");
    let custom = "id = \"claude\"\nname = \"Meu Claude\"\nhome = \"~/.claude\"\nmirror = \"claude-home\"\nfiles = [\"CLAUDE.md\"]\n";
    write(&ctx.repo.join("adapters/claude.toml"), custom);
    write(&ctx.repo.join("adapters/novo.toml"), &custom.replace("\"claude\"", "\"novo\"").replace(".claude", ".novo"));
    let all = adapter::load(&ctx.repo).unwrap();
    assert_eq!(all.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["claude", "codex", "novo"]);
    assert_eq!(all[0].name, "Meu Claude");

    for bad in ["files = [\"../../.ssh/id_rsa\"]", "mirror = \"/tmp/x\"", "home = \"/etc\"", "campo_novo = 1"] {
        let text = format!("id = \"z\"\nname = \"Z\"\nhome = \"~/.z\"\nmirror = \"z-home\"\n{bad}\n");
        // a última definição de uma chave repetida é erro de TOML; ambos os casos devem falhar
        assert!(adapter::parse("teste", &text).is_err(), "deveria rejeitar: {bad}");
    }
}

#[test]
fn cli_funciona_de_ponta_a_ponta() {
    let sb = Sandbox::new();
    let ctx = sb.ctx("ana");
    seed(&ctx);
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_skill-backup"))
            .args(args)
            .arg("--repo")
            .arg(&ctx.repo)
            .env("SKILL_BACKUP_HOME", &ctx.home)
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let (ok, out) = run(&["backup", "--dry-run"]);
    assert!(ok && out.contains("+ settings.json") && out.contains("simulação"), "{out}");
    assert!(!ctx.repo.join("claude-home").exists(), "dry-run não pode gravar");

    let (ok, out) = run(&["backup", "--no-git"]);
    assert!(ok && out.contains("7 alteração(ões)"), "{out}");
    let (ok, out) = run(&["status"]);
    assert!(ok && out.contains("nada a fazer"), "{out}");
    let (ok, out) = run(&["doctor"]);
    assert!(ok && out.contains("Claude Code [claude]") && out.contains("Codex CLI [codex]"), "{out}");
    assert!(!run(&["apagar-tudo"]).0);
}
