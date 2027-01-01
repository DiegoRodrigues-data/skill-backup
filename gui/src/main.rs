//! Janela do Skill Backup. Toda a lógica vem do núcleo (`skill-backup`); aqui só se liga a interface a ele.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use skill_backup::adapter::{self, Adapter};
use skill_backup::diff::{self, Preview, Tag};
use skill_backup::engine::{self, Ctx, Plan};
use skill_backup::inventory::{self, Category, Module, Status};
use skill_backup::sync::{self, Change, Kind};
use skill_backup::settings::{self, Settings};
use skill_backup::{cloud, paths, remote, repo};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

slint::include_modules!();

const INVENTORY: i32 = 0;
const BACKUP: i32 = 1;
const RESTORE: i32 = 2;
const SETUP: i32 = 3;

const INFO: i32 = 0;
const OK: i32 = 1;
const WARN: i32 = 2;
const ERROR: i32 = 3;

const MAX_LOG: usize = 200;

struct Item {
    tool: usize,
    change: Change,
    checked: bool,
}

/// O que a última varredura achou de uma ferramenta. `None` = a direção não se aplica.
struct Scan {
    backup: Option<Plan>,
    restore: Option<Plan>,
}

struct App {
    started: Instant,
    home: PathBuf,
    repo: Option<PathBuf>,
    settings: Settings,
    /// Pastas mostradas na tela de destinos (detectadas + adicionadas à mão).
    folders: Vec<cloud::Folder>,
    adapters: Vec<Adapter>,
    scans: Vec<Scan>,
    /// (ferramenta, módulo) — tudo, e os índices visíveis com o filtro atual.
    modules: Vec<(usize, Module)>,
    visible: Vec<usize>,
    items: Vec<Item>,
    selected: Option<usize>,
    log: Rc<VecModel<LogRow>>,
    /// Avisos já registrados, para não repetir a cada varredura.
    logged: HashSet<String>,
}

impl App {
    fn ctx(&self) -> Option<Ctx> {
        Some(Ctx { home: self.home.clone(), repo: self.repo.clone()? })
    }

    /// O mais recente fica no topo.
    fn log(&self, level: i32, text: impl Into<SharedString>) {
        let s = self.started.elapsed().as_secs();
        let time = format!("T+{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
        self.log.insert(0, LogRow { time: time.into(), level, text: text.into() });
        if self.log.row_count() > MAX_LOG {
            self.log.remove(MAX_LOG);
        }
    }

    fn log_once(&mut self, level: i32, text: &str) {
        if self.logged.insert(text.to_string()) {
            self.log(level, text);
        }
    }
}

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

fn mono_font() -> &'static str {
    match std::env::consts::OS {
        "macos" => "Menlo",
        "windows" => "Consolas",
        _ => "DejaVu Sans Mono",
    }
}

fn human(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0).replace('.', ","),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0).replace('.', ","),
    }
}

/// Plano de uma ferramenta numa direção; `None` quando a direção não se aplica a ela.
fn plan_for(ad: &Adapter, ctx: &Ctx, page: i32, stamp: &str) -> Result<Option<Plan>, String> {
    Ok(match page {
        BACKUP if ctx.detected(ad) => Some(engine::plan_backup(ad, ctx)?),
        RESTORE if ctx.has_mirror(ad) => Some(engine::plan_restore(ad, ctx, stamp)?),
        _ => None,
    })
}

fn fail(app: &App, ui: &AppWindow, error: String) {
    app.log(ERROR, error.as_str());
    ui.set_message(error.into());
    ui.set_message_error(true);
}

/// Compara máquina e repositório e atualiza telemetria, inventário e contadores.
fn scan(app: &mut App, ui: &AppWindow) -> Result<(), String> {
    let began = Instant::now();
    app.scans.clear();
    app.modules.clear();
    ui.set_repo_path(app.repo.as_ref().map(|p| p.display().to_string()).unwrap_or_default().into());
    ui.set_ready(app.repo.is_some());
    let mut tools = Vec::new();
    let (mut plugins, mut roots) = (0, Vec::new());
    if let Some(ctx) = app.ctx() {
        app.adapters = adapter::load(&ctx.repo)?;
        let stamp = paths::stamp_utc();
        for (i, ad) in app.adapters.iter().enumerate() {
            let backup = plan_for(ad, &ctx, BACKUP, &stamp)?;
            let restore = plan_for(ad, &ctx, RESTORE, &stamp)?;
            app.modules.extend(inventory::build(ad, &ctx, backup.as_ref())?.into_iter().map(|m| (i, m)));
            plugins += inventory::plugin_count(ad, &ctx);
            roots.extend(repo::mirror_roots(ad));
            tools.push(ToolRow {
                name: ad.name.as_str().into(),
                home: ad.home.as_str().into(),
                detected: ctx.detected(ad),
                has_backup: ctx.has_mirror(ad),
            });
            app.scans.push(Scan { backup, restore });
        }
    }
    let changes = |p: &Option<Plan>| p.as_ref().map_or(0, |p| p.changes.len());
    let save: usize = app.scans.iter().map(|s| changes(&s.backup)).sum();
    let apply: usize = app.scans.iter().map(|s| changes(&s.restore)).sum();
    let count = |c: Category| app.modules.iter().filter(|(_, m)| m.category == c).count() as i32;
    let files: usize = app.modules.iter().map(|(_, m)| m.files).sum();
    let synced: usize = app.modules.iter().map(|(_, m)| m.synced).sum();
    // 100% só quando não há mesmo nada pendente em nenhuma direção.
    let percent = match (synced * 100).checked_div(files).unwrap_or(0) as i32 {
        p if save + apply > 0 => p.min(99),
        p => p,
    };
    ui.set_tools(model(tools));
    ui.set_total_save(save as i32);
    ui.set_total_apply(apply as i32);
    ui.set_stat_skills(count(Category::Skill));
    ui.set_stat_memories(count(Category::Memory));
    ui.set_stat_plugins(plugins as i32);
    ui.set_stat_files(files as i32);
    ui.set_stat_size(human(app.modules.iter().map(|(_, m)| m.bytes).sum()).into());
    ui.set_sync_percent(percent);

    let git = app.repo.as_ref().and_then(|r| repo::git_info(r, &roots));
    let (commit, detail, warn) = match &git {
        None => ("SEM GIT".to_string(), "sem versionamento".to_string(), true),
        Some(g) => (
            g.last_commit.clone().unwrap_or_else(|| "NENHUM".into()),
            match g.uncommitted {
                0 => "tudo commitado".to_string(),
                n => format!("{n} arquivo(s) sem commit"),
            },
            g.uncommitted > 0 || g.last_commit.is_none(),
        ),
    };
    ui.set_stat_commit(commit.into());
    ui.set_stat_commit_detail(detail.into());
    ui.set_stat_commit_warn(warn);

    if app.repo.is_some() {
        let messages: Vec<(i32, String)> = app
            .scans
            .iter()
            .flat_map(|s| [&s.backup, &s.restore])
            .flatten()
            .flat_map(|p| p.notes.iter().map(|n| (INFO, n.clone())).chain(p.warnings.iter().map(|w| (WARN, w.clone()))))
            .collect();
        for (level, text) in messages {
            app.log_once(level, &text);
        }
        let ms = began.elapsed().as_millis();
        app.log(INFO, format!("Varredura em {ms} ms: {files} arquivos, {save} para salvar, {apply} para aplicar."));
    }
    show_destinations(app, ui, &roots, git.as_ref());
    show_modules(app, ui);
    Ok(())
}

/// Situação de cada destino, e o resumo que o modo simples mostra.
fn show_destinations(app: &App, ui: &AppWindow, roots: &[String], git: Option<&repo::GitInfo>) {
    let dest = |name: &str, detail: String, level: i32| DestRow { name: name.into(), detail: detail.into(), level };
    let (save, apply) = (ui.get_total_save(), ui.get_total_apply());
    let mut rows = Vec::new();
    let mut unsent = 0;
    let mut manual = false;
    ui.set_push_enabled(app.settings.push);
    ui.set_remote_url("".into());
    if let Some(dir) = &app.repo {
        rows.push(match save {
            0 => dest("Este computador", "em dia".into(), 0),
            n => dest("Este computador", format!("{n} alteração(ões) para salvar"), 1),
        });
        let info = remote::info(dir);
        if let Some(url) = &info.url {
            ui.set_remote_url(url.as_str().into());
            let name = if url.contains("github.com") { "GitHub" } else { "Servidor git" };
            let waiting = info.ahead + git.map_or(0, |g| g.uncommitted);
            rows.push(if info.behind > 0 {
                dest(name, format!("{} novidade(s) no servidor para baixar", info.behind), 1)
            } else if waiting > 0 || !info.tracked {
                let how = if app.settings.push { "falta enviar" } else { "falta enviar (envio manual)" };
                unsent += app.settings.push as usize;
                manual = !app.settings.push;
                dest(name, how.into(), 1)
            } else {
                dest(name, "em dia".into(), 0)
            });
        } else {
            rows.push(dest("GitHub", "não conectado".into(), 3));
        }
        for folder in &app.settings.folders {
            let name = cloud::service(folder);
            rows.push(match cloud::copy(dir, folder, roots, false) {
                Ok(0) => dest(name, "em dia".into(), 0),
                Ok(n) => {
                    unsent += 1;
                    dest(name, format!("{n} arquivo(s) para copiar"), 1)
                }
                Err(e) => dest(name, e, 2),
            });
        }
        if app.settings.folders.is_empty() {
            rows.push(dest("Pasta na nuvem", "nenhuma ligada".into(), 3));
        }
    }
    ui.set_destinations(model(rows));
    let (state, title, text) = if app.repo.is_none() {
        (0, "Vamos começar".to_string(), "Escolha se este é seu primeiro backup ou se você já tem um guardado em outro lugar.".to_string())
    } else if save > 0 {
        let count = |k: Kind| {
            app.scans.iter().filter_map(|s| s.backup.as_ref()).flat_map(|p| &p.changes).filter(|c| c.kind == k).count()
        };
        let parts: Vec<String> = [(Kind::New, "novo(s)"), (Kind::Changed, "modificado(s)"), (Kind::Removed, "a remover do backup")]
            .iter()
            .filter_map(|&(k, name)| Some(count(k)).filter(|&n| n > 0).map(|n| format!("{n} {name}")))
            .collect();
        let title = if save == 1 { "1 arquivo para salvar".into() } else { format!("{save} arquivos para salvar") };
        (1, title, format!("{}.", parts.join(", ")))
    } else if unsent > 0 {
        (2, "Falta enviar às cópias".into(), "O backup neste computador está em dia, mas nem todos os destinos receberam.".into())
    } else if apply > 0 {
        (3, "Nada para salvar".into(), "Há itens no backup que não estão iguais nesta máquina: veja Restaurar, ao lado.".into())
    } else if manual {
        (3, "Salvo neste computador".into(), "Falta enviar ao servidor git. Faça o commit você mesmo ou use Conectar GitHub ou nuvem › Enviar agora.".into())
    } else {
        (3, "Tudo salvo".into(), format!("{} arquivos protegidos. Não há nada a fazer.", ui.get_stat_files()))
    };
    ui.set_state(state);
    ui.set_state_title(title.into());
    ui.set_state_text(text.into());
}

/// Conta do GitHub e pastas de nuvem: só na tela de destinos, porque a detecção pode fazer
/// o macOS pedir permissão de acesso às pastas.
fn load_setup(app: &mut App, ui: &AppWindow) {
    ui.set_gh_installed(remote::gh_path().is_some());
    ui.set_account(remote::account().unwrap_or_default().into());
    let url = ui.get_remote_url();
    let name = url.strip_prefix("https://github.com/").map_or("skill-backup-dados", |n| n.trim_end_matches(".git"));
    ui.set_github_name(name.into());
    app.folders = cloud::detect(&app.home);
    for path in &app.settings.folders {
        if !app.folders.iter().any(|f| &f.path == path) {
            app.folders.push(cloud::Folder { name: cloud::service(path).into(), path: path.clone() });
        }
    }
    let rows = app.folders.iter().map(|f| FolderRow {
        name: f.name.as_str().into(),
        path: f.path.display().to_string().into(),
        active: app.settings.folders.contains(&f.path),
        has_copy: repo::is_data_repo(&f.path.join(cloud::SUBDIR)),
    });
    ui.set_folders(model(rows.collect()));
}

/// Site, GitHub e LinkedIn do autor, na ordem dos botões do card.
const AUTHOR_LINKS: [&str; 3] = [
    "https://www.diegorodrigues.com.br/",
    "https://github.com/DiegoRodrigues-data",
    "https://www.linkedin.com/in/diego-rodrigues-ph-d-914a395a/",
];

type Report = Vec<(i32, String)>;

/// Roda algo demorado (rede, cópia) fora da thread da janela; o resultado volta por `job-done`.
fn start(ui: &AppWindow, label: &str, work: impl FnOnce(slint::Weak<AppWindow>) -> Report + Send + 'static) -> Result<(), String> {
    if ui.get_busy() {
        return Err("aguarde a operação atual terminar".into());
    }
    ui.set_busy(true);
    ui.set_busy_text(label.into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let report = work(weak.clone());
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let rows = report.into_iter().map(|(level, text)| LogRow { time: "".into(), level, text: text.into() });
            ui.invoke_job_done(model(rows.collect()));
        });
    });
    Ok(())
}

fn one(result: Result<String, String>) -> Report {
    vec![result.map_or_else(|e| (ERROR, e), |text| (OK, text))]
}

/// Leva o repositório às pastas ligadas e, se pedido, ao servidor git. `done` é o que já
/// aconteceu antes (o backup local), para aparecer na mesma mensagem.
fn deliver(app: &App, ui: &AppWindow, push: bool, done: Report) -> Result<(), String> {
    let dir = app.repo.clone().ok_or("escolha a pasta de backup primeiro")?;
    let roots: Vec<String> = app.adapters.iter().flat_map(repo::mirror_roots).collect();
    let folders = app.settings.folders.clone();
    start(ui, "ENVIANDO AOS DESTINOS…", move |_| {
        let mut report = done;
        for folder in &folders {
            let name = cloud::service(folder);
            report.push(match cloud::copy(&dir, folder, &roots, true) {
                Ok(n) => (OK, format!("{name}: {n} arquivo(s) atualizados.")),
                Err(e) => (ERROR, format!("{name}: {e}")),
            });
        }
        if push {
            report.extend(one(remote::send(&dir, &roots)));
        }
        if report.is_empty() {
            report.push((WARN, "Nenhum destino ligado: conecte o GitHub ou marque uma pasta.".into()));
        }
        report
    })
}

fn show_modules(app: &mut App, ui: &AppWindow) {
    let wanted = match ui.get_filter() {
        1 => Some(Category::Skill),
        2 => Some(Category::Memory),
        3 => Some(Category::Plugin),
        4 => Some(Category::Config),
        5 => Some(Category::Other),
        _ => None,
    };
    let search = ui.get_search().trim().to_lowercase();
    app.visible = (0..app.modules.len())
        .filter(|&i| {
            let m = &app.modules[i].1;
            wanted.is_none_or(|c| c == m.category) && m.path.to_lowercase().contains(&search)
        })
        .collect();
    // O que tem pendência aparece primeiro; o resto mantém a ordem.
    app.visible.sort_by_key(|&i| app.modules[i].1.status == Status::Synced);
    ui.set_modules(model(app.visible.iter().map(|&i| module_row(&app.modules[i].1)).collect()));
    let pending = app.modules.iter().filter(|(_, m)| m.status != Status::Synced);
    ui.set_pending(model(pending.map(|(_, m)| module_row(m)).collect()));
}

fn module_row(m: &Module) -> ModuleRow {
    ModuleRow {
        kind: match m.category {
            Category::Skill => "SKILL",
            Category::Memory => "MEMÓRIA",
            Category::Plugin => "PLUGIN",
            Category::Config => "CONFIG",
            Category::Other => "OUTRO",
        }
        .into(),
        name: m.name.as_str().into(),
        path: m.path.as_str().into(),
        files: if m.synced == m.files { m.files.to_string() } else { format!("{}/{}", m.synced, m.files) }.into(),
        size: human(m.bytes).into(),
        status: match m.status {
            Status::Synced => 0,
            Status::New => 1,
            Status::Changed => 2,
            Status::RepoOnly => 3,
        },
    }
}

fn row(item: &Item, many_tools: bool, adapters: &[Adapter]) -> ChangeRow {
    let (dir, name) = item.change.show.rsplit_once('/').unwrap_or(("", &item.change.show));
    let tool = if many_tools { format!("{} · ", adapters[item.tool].name) } else { String::new() };
    ChangeRow {
        kind: match item.change.kind {
            Kind::New => 0,
            Kind::Changed => 1,
            Kind::Removed => 2,
        },
        name: name.into(),
        dir: format!("{tool}{}", if dir.is_empty() { "(raiz)" } else { dir }).into(),
        checked: item.checked,
    }
}

fn show_rows(app: &App, ui: &AppWindow) {
    let many = app.items.iter().any(|i| i.tool != app.items[0].tool);
    ui.set_changes(model(app.items.iter().map(|i| row(i, many, &app.adapters)).collect()));
    ui.set_checked_count(app.items.iter().filter(|i| i.checked).count() as i32);
}

fn show_diff(app: &App, ui: &AppWindow) {
    ui.set_selected(app.selected.map_or(-1, |i| i as i32));
    let Some(item) = app.selected.and_then(|i| app.items.get(i)) else {
        ui.set_diff_title("".into());
        ui.set_diff_note("".into());
        ui.set_diff(model(Vec::new()));
        return;
    };
    let what = match item.change.kind {
        Kind::New => "arquivo novo",
        Kind::Changed => "modificado",
        Kind::Removed => "sai do repositório (não existe mais nesta máquina)",
    };
    ui.set_diff_title(format!("{}  —  {what}", item.change.show).into());
    let (note, rows) = match diff::preview(&item.change) {
        Preview::Binary => ("Arquivo binário: não há texto para comparar.", Vec::new()),
        Preview::TooBig => ("Arquivo grande demais para mostrar a diferença aqui.", Vec::new()),
        Preview::Text(lines) if lines.is_empty() => ("O conteúdo é igual; só as permissões mudam.", Vec::new()),
        Preview::Text(lines) => ("", lines),
    };
    ui.set_diff_note(note.into());
    let tag = |t: Tag| match t {
        Tag::Same => 0,
        Tag::Add => 1,
        Tag::Del => 2,
        Tag::Gap => 3,
    };
    ui.set_diff(model(rows.into_iter().map(|l| DiffRow { tag: tag(l.tag), text: l.text.into() }).collect()));
}

/// Varre e abre uma página; nas de revisão, lista as alterações com tudo marcado.
fn open_page(app: &mut App, ui: &AppWindow, page: i32) -> Result<(), String> {
    // Revisão por arquivo só existe no modo Dev; sem repositório, o modo Dev pede um.
    let page = match page {
        BACKUP | RESTORE if !app.settings.dev => INVENTORY,
        p if app.repo.is_none() && app.settings.dev => p.max(SETUP),
        p => p,
    };
    app.items.clear();
    app.selected = None;
    let scanned = scan(app, ui);
    if page == SETUP {
        load_setup(app, ui);
    }
    ui.set_confirm_restore(false);
    if page == BACKUP || page == RESTORE {
        for (tool, s) in app.scans.iter().enumerate() {
            let plan = if page == BACKUP { &s.backup } else { &s.restore };
            let changes = plan.iter().flat_map(|p| p.changes.iter().cloned());
            app.items.extend(changes.map(|change| Item { tool, change, checked: true }));
        }
        app.selected = (!app.items.is_empty()).then_some(0);
    }
    show_rows(app, ui);
    show_diff(app, ui);
    ui.set_page(page);
    scanned
}

/// Do inventário para a revisão: abre o primeiro arquivo pendente do módulo.
fn open_module(app: &mut App, ui: &AppWindow, index: i32) -> Result<(), String> {
    let found = usize::try_from(index).ok().and_then(|i| app.visible.get(i)).map(|&i| app.modules[i].clone());
    let Some((tool, module)) = found else { return Ok(()) };
    let page = if module.status == Status::RepoOnly { RESTORE } else { BACKUP };
    open_page(app, ui, page)?;
    let mut module = module;
    if page == RESTORE && module.category == Category::Memory {
        // Na restauração o caminho já vem com o home desta máquina no lugar de @HOME.
        module.path = module.path.replacen("@HOME", &paths::encode(&app.home.to_string_lossy()), 1);
    }
    let first = app.items.iter().position(|i| i.tool == tool && module.contains(&i.change.show));
    app.selected = first.or(app.selected);
    show_diff(app, ui);
    Ok(())
}

/// Aplica o que está marcado (ou tudo, no modo simples) e devolve a mensagem de resultado.
fn apply(app: &App, page: i32, everything: bool) -> Result<String, String> {
    let ctx = app.ctx().ok_or("escolha o repositório primeiro")?;
    let prune_root: &Path = if page == BACKUP { &ctx.repo } else { &ctx.home };
    let (stamp, mut done, mut roots) = (paths::stamp_utc(), 0, Vec::new());
    let mut safety: Option<PathBuf> = None;
    for (tool, ad) in app.adapters.iter().enumerate() {
        let chosen: HashSet<&Path> =
            app.items.iter().filter(|i| i.checked && i.tool == tool).map(|i| i.change.dst.as_path()).collect();
        if chosen.is_empty() && !everything {
            continue;
        }
        // Planeja de novo: a janela pode estar aberta há horas, e o conteúdo mesclado de
        // ~/.claude.json calculado lá atrás apagaria o que o Claude gravou nesse meio-tempo.
        let Some(plan) = plan_for(ad, &ctx, page, &stamp)? else { continue };
        for c in plan.changes.iter().filter(|c| everything || chosen.contains(c.dst.as_path())) {
            if c.safety.is_some() && c.dst.is_file() {
                safety = plan.safety.clone();
            }
            sync::apply(c, prune_root).map_err(|e| format!("{}: {e} ({done} arquivo(s) já aplicados)", c.dst.display()))?;
            done += 1;
        }
        roots.extend(repo::mirror_roots(ad));
        if page == RESTORE {
            engine::fix_executables(ad, &ctx)?;
        }
    }
    if page == BACKUP {
        let git = if repo::git_add(&ctx.repo, &roots) && !app.settings.push { " git add feito; o commit fica com você." } else { "" };
        return Ok(format!("Backup feito: {done} arquivo(s).{git}"));
    }
    let saved = safety.map(|dir| format!(" Estado anterior salvo em {}.", dir.display())).unwrap_or_default();
    Ok(format!("Restaurado: {done} arquivo(s) nesta máquina.{saved}"))
}

/// Grava a janela como BMP de 24 bits (só para conferir a interface em desenvolvimento).
fn save_snapshot(ui: &AppWindow, path: &str) -> Result<(), String> {
    let shot = ui.window().take_snapshot().map_err(|e| e.to_string())?;
    let (w, h) = (shot.width() as usize, shot.height() as usize);
    let row = (w * 3).div_ceil(4) * 4;
    let mut out = Vec::with_capacity(54 + row * h);
    out.extend(b"BM");
    out.extend(((54 + row * h) as u32).to_le_bytes());
    out.extend([0u8; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((w as i32).to_le_bytes());
    out.extend((-(h as i32)).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend([0u8; 24]);
    for line in shot.as_slice().chunks(w) {
        for p in line {
            out.extend([p.b, p.g, p.r]);
        }
        out.resize(out.len() + row - w * 3, 0);
    }
    std::fs::write(path, out).map_err(|e| format!("{path}: {e}"))
}

struct Args {
    repo: Option<PathBuf>,
    page: i32,
    /// Modo só desta execução (sem salvar).
    dev: Option<bool>,
    snapshot: Option<String>,
    /// Ações para conferir a interface sem mouse: "select=2,toggle=1,all=0,apply,repo=/pasta".
    script: Vec<(String, String)>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args { repo: None, page: INVENTORY, dev: None, snapshot: None, script: Vec::new() };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} precisa de um valor"));
        match a.as_str() {
            "--repo" => args.repo = Some(value("--repo")?.into()),
            "--page" => {
                args.page = match value("--page")?.as_str() {
                    "backup" => BACKUP,
                    "restore" => RESTORE,
                    "destinos" => SETUP,
                    _ => INVENTORY,
                }
            }
            "--mode" => args.dev = Some(value("--mode")? == "dev"),
            "--snapshot" => args.snapshot = Some(value("--snapshot")?),
            "--script" => {
                args.script = value("--script")?
                    .split(',')
                    .map(|step| {
                        let (name, n) = step.split_once('=').unwrap_or((step, "0"));
                        (name.to_string(), n.to_string())
                    })
                    .collect()
            }
            other => return Err(format!("opção desconhecida: {other}")),
        }
    }
    Ok(args)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args()?;
    let ui = AppWindow::new()?;
    ui.global::<Hud>().set_mono(mono_font().into());

    let app = Rc::new(RefCell::new(App {
        started: Instant::now(),
        home: paths::home_dir().ok_or("não consegui descobrir a pasta do usuário")?,
        repo: repo::find(args.repo).ok(),
        settings: Settings::default(),
        folders: Vec::new(),
        adapters: Vec::new(),
        scans: Vec::new(),
        modules: Vec::new(),
        visible: Vec::new(),
        items: Vec::new(),
        selected: None,
        log: Rc::new(VecModel::default()),
        logged: HashSet::new(),
    }));
    ui.set_log(app.borrow().log.clone().into());

    // Cada callback roda a ação e, se der erro, mostra na faixa de mensagem.
    macro_rules! on {
        ($setter:ident, |$app:ident, $ui:ident $(, $arg:ident)*| $body:expr) => {{
            let (state, weak) = (app.clone(), ui.as_weak());
            ui.$setter(move |$($arg),*| {
                let Some($ui) = weak.upgrade() else { return };
                let $app = &mut *state.borrow_mut();
                let result = (|| -> Result<(), String> { $body })();
                if let Err(e) = result {
                    fail($app, &$ui, e);
                }
            });
        }};
    }

    on!(on_open_page, |app, ui, page| {
        ui.set_message("".into());
        open_page(app, &ui, page)
    });
    on!(on_rescan, |app, ui| {
        ui.set_message("".into());
        let page = ui.get_page();
        open_page(app, &ui, page)
    });
    on!(on_refilter, |app, ui| {
        show_modules(app, &ui);
        Ok(())
    });
    on!(on_open_module, |app, ui, index| {
        ui.set_message("".into());
        open_module(app, &ui, index)
    });
    on!(on_clear_log, |app, _ui| {
        app.log.set_vec(Vec::new());
        Ok(())
    });
    on!(on_select, |app, ui, index| {
        app.selected = usize::try_from(index).ok().filter(|&i| i < app.items.len());
        show_diff(app, &ui);
        Ok(())
    });
    on!(on_toggle, |app, ui, index| {
        if let Some(item) = app.items.get_mut(index as usize) {
            item.checked = !item.checked;
        }
        show_rows(app, &ui);
        Ok(())
    });
    on!(on_toggle_all, |app, ui, checked| {
        app.items.iter_mut().for_each(|i| i.checked = checked);
        show_rows(app, &ui);
        Ok(())
    });
    /// Faz o backup local ou a restauração; depois de um backup, segue para os destinos.
    fn execute(app: &mut App, ui: &AppWindow, page: i32, everything: bool) -> Result<(), String> {
        if ui.get_busy() {
            return Err("aguarde a operação atual terminar".into());
        }
        let outcome = apply(app, page, everything);
        // Mesmo com erro no meio, a lista é refeita para mostrar o que ficou pendente.
        let rescanned = open_page(app, ui, ui.get_page());
        let text = outcome?;
        if page == BACKUP && (app.settings.push || !app.settings.folders.is_empty()) {
            return deliver(app, ui, app.settings.push, vec![(OK, text)]);
        }
        app.log(OK, text.as_str());
        ui.set_message_error(false);
        ui.set_message(text.into());
        rescanned
    }
    on!(on_apply, |app, ui| {
        let page = ui.get_page();
        execute(app, &ui, page, false)
    });
    on!(on_backup_all, |app, ui| execute(app, &ui, BACKUP, true));
    on!(on_restore_all, |app, ui| execute(app, &ui, RESTORE, true));
    on!(on_send_all, |app, ui| {
        let push = !ui.get_remote_url().is_empty();
        // No modo simples, com envio manual, o botão da tela inicial só leva às pastas.
        deliver(app, &ui, push && (app.settings.push || ui.get_page() == SETUP), Vec::new())
    });
    on!(on_job_done, |app, ui, rows| {
        ui.set_busy(false);
        // Depois de baixar um backup existente, a pasta nova passa a valer.
        if app.repo.is_none() {
            app.repo = repo::saved();
        }
        ui.set_login_code("".into());
        let page = ui.get_page();
        let rescanned = open_page(app, &ui, page);
        let rows: Vec<LogRow> = rows.iter().collect();
        for r in &rows {
            app.log(r.level, r.text.clone());
        }
        ui.set_message_error(rows.iter().any(|r| r.level == ERROR));
        ui.set_message(rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join("\n").into());
        rescanned
    });
    on!(on_job_code, |_app, ui, code| {
        ui.set_login_code(code);
        Ok(())
    });
    on!(on_open_link, |_app, _ui, index| {
        AUTHOR_LINKS.get(index as usize).map_or(Ok(()), |url| skill_backup::open_url(url))
    });
    on!(on_set_mode, |app, ui, dev| {
        app.settings.dev = dev;
        ui.set_dev(dev);
        settings::save(&app.settings)?;
        let page = ui.get_page();
        open_page(app, &ui, page)
    });
    on!(on_toggle_push, |app, ui| {
        app.settings.push = !app.settings.push;
        settings::save(&app.settings)?;
        open_page(app, &ui, SETUP)
    });
    on!(on_toggle_folder, |app, ui, index| {
        let Some(path) = app.folders.get(index as usize).map(|f| f.path.clone()) else { return Ok(()) };
        if app.settings.folders.contains(&path) {
            app.settings.folders.retain(|p| p != &path);
        } else {
            if let Some(dir) = &app.repo {
                cloud::check(dir, &path)?;
            }
            app.settings.folders.push(path);
        }
        settings::save(&app.settings)?;
        open_page(app, &ui, SETUP)
    });
    on!(on_add_folder, |app, ui, text| {
        let path = PathBuf::from(text.trim());
        if !path.is_absolute() || !path.is_dir() {
            return Err(format!("Pasta não encontrada (use o caminho completo): {}", path.display()));
        }
        if let Some(dir) = &app.repo {
            cloud::check(dir, &path)?;
        }
        if !app.settings.folders.contains(&path) {
            app.settings.folders.push(path);
        }
        settings::save(&app.settings)?;
        open_page(app, &ui, SETUP)
    });
    on!(on_use_folder, |app, ui, index| {
        let Some(path) = app.folders.get(index as usize).map(|f| f.path.join(cloud::SUBDIR)) else { return Ok(()) };
        repo::save(&path)?;
        app.repo = Some(path);
        open_page(app, &ui, INVENTORY)
    });
    on!(on_new_folder, |app, ui| {
        let path = app.home.join(cloud::SUBDIR);
        std::fs::create_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        repo::save(&path)?;
        app.repo = Some(path);
        open_page(app, &ui, INVENTORY)
    });
    /// Login com o código mostrado na janela.
    fn login(weak: &slint::Weak<AppWindow>) -> Result<(), String> {
        remote::login(|code| {
            let code = SharedString::from(code);
            let _ = weak.upgrade_in_event_loop(move |ui| ui.invoke_job_code(code));
        })
    }
    on!(on_login, |_app, ui| {
        start(&ui, "ESPERANDO VOCÊ ENTRAR NO GITHUB…", |weak| one(login(&weak).map(|_| "Conta do GitHub conectada.".to_string())))
    });
    on!(on_connect_github, |app, ui, name| {
        let dir = app.repo.clone().unwrap_or_else(|| app.home.join(cloud::SUBDIR));
        let new = app.repo.is_none();
        start(&ui, "CONECTANDO AO GITHUB…", move |weak| {
            let signed = if remote::account().is_none() { login(&weak) } else { Ok(()) };
            let _ = weak.upgrade_in_event_loop(|ui| ui.set_login_code("".into()));
            one(signed.and_then(|_| {
                let text = remote::connect_github(&dir, &name)?;
                if new {
                    repo::save(&dir)?;
                }
                Ok(text)
            }))
        })
    });
    // Fora do on!: não mexe no estado, só encerra o `gh`; o resultado volta por job-done.
    ui.on_cancel_login(remote::cancel_login);
    on!(on_connect_url, |app, ui, url| {
        let dir = app.repo.clone().ok_or("escolha a pasta de backup primeiro")?;
        let old = remote::set_url(&dir, &url)?;
        if let Some(old) = old {
            app.log(WARN, format!("Servidor trocado; o anterior era {old}"));
        }
        ui.set_message_error(false);
        ui.set_message("Servidor conectado. Use ENVIAR AGORA para o primeiro envio.".into());
        open_page(app, &ui, SETUP)
    });
    on!(on_clone_url, |app, ui, url| {
        let dir = app.home.join(cloud::SUBDIR);
        start(&ui, "BAIXANDO O BACKUP…", move |_| {
            one(remote::clone(&url, &dir)
                .and_then(|_| repo::save(&dir))
                .map(|_| format!("Backup baixado em {}.", dir.display())))
        })
    });
    on!(on_fetch, |app, ui| {
        let dir = app.repo.clone().ok_or("escolha a pasta de backup primeiro")?;
        start(&ui, "BAIXANDO NOVIDADES…", move |_| one(remote::fetch(&dir)))
    });
    on!(on_set_repo, |app, ui, text| {
        let path = PathBuf::from(text.trim());
        if !path.is_dir() {
            return Err(format!("Pasta não encontrada: {}", path.display()));
        }
        repo::save(&path)?;
        app.repo = Some(path);
        ui.set_message("".into());
        open_page(app, &ui, INVENTORY)
    });

    {
        let state = &mut *app.borrow_mut();
        match settings::load() {
            Ok(s) => state.settings = s,
            Err(e) => state.log(ERROR, e),
        }
        if let Some(dev) = args.dev {
            state.settings.dev = dev;
        }
        ui.set_dev(state.settings.dev);
    }
    ui.invoke_open_page(args.page);
    for (step, value) in &args.script {
        let n: i32 = value.parse().unwrap_or(0);
        match step.as_str() {
            "select" => ui.invoke_select(n),
            "toggle" => ui.invoke_toggle(n),
            "all" => ui.invoke_toggle_all(n != 0),
            "apply" => ui.invoke_apply(),
            "page" => ui.invoke_open_page(n),
            "module" => ui.invoke_open_module(n),
            "filter" => {
                ui.set_filter(n);
                ui.invoke_refilter();
            }
            "search" => {
                ui.set_search(value.into());
                ui.invoke_refilter();
            }
            "repo" => ui.invoke_set_repo(value.into()),
            "mode" => ui.invoke_set_mode(value == "dev"),
            "backup" => ui.invoke_backup_all(),
            "restore" => ui.invoke_restore_all(),
            "confirm" => ui.set_confirm_restore(true),
            "send" => ui.invoke_send_all(),
            "push" => ui.invoke_toggle_push(),
            "connect" => ui.invoke_connect_url(value.into()),
            "clone" => ui.invoke_clone_url(value.into()),
            "add" => ui.invoke_add_folder(value.into()),
            "new" => ui.invoke_new_folder(),
            "github" => ui.invoke_connect_github(value.into()),
            "size" => {
                let (w, h) = value.split_once('x').unwrap_or(("1240", "800"));
                ui.window().set_size(slint::LogicalSize::new(w.parse().unwrap_or(1240.0), h.parse().unwrap_or(800.0)));
            }
            "login" => ui.invoke_login(),
            other => return Err(format!("passo desconhecido em --script: {other}").into()),
        }
    }

    // Espera as operações em segundo plano (exceto login, que depende da pessoa).
    let timer = slint::Timer::default();
    if let Some(path) = args.snapshot {
        let weak = ui.as_weak();
        timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(400), move || {
            if let Some(ui) = weak.upgrade() {
                if ui.get_busy() && ui.get_login_code().is_empty() {
                    return;
                }
                if let Err(e) = save_snapshot(&ui, &path) {
                    eprintln!("erro: {e}");
                }
            }
            let _ = slint::quit_event_loop();
        });
    }
    let ended = ui.run();
    remote::cancel_login();
    ended?;
    Ok(())
}
