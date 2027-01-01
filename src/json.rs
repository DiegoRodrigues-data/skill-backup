//! Bloco de um JSON que vive fora da pasta da ferramenta (ex.: mcpServers de ~/.claude.json).
use crate::adapter::JsonBlock;
use serde_json::{Map, Value};

pub const REDACTED: &str = "<REDACTED>";

fn secret_name(name: &str, names: &[String]) -> bool {
    let up = name.to_uppercase();
    names.iter().any(|n| up.contains(&n.to_uppercase()))
}

fn sorted(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            Value::Object(keys.into_iter().map(|k| (k.clone(), sorted(&m[k]))).collect())
        }
        Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

fn pretty(v: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(v).map(|s| s + "\n").map_err(|e| e.to_string())
}

fn object(text: &str, what: &str) -> Result<Map<String, Value>, String> {
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => Ok(m),
        Ok(_) => Err(format!("{what}: o conteúdo não é um objeto JSON")),
        Err(e) => Err(format!("{what}: JSON inválido ({e})")),
    }
}

/// Segredos passados em `args` não são redigidos; só avisamos.
fn suspicious_args(args: &[Value], names: &[String]) -> bool {
    const PREFIXES: [&str; 7] = ["sk-", "ghp_", "gho_", "xoxb-", "xoxp-", "AKIA", "Bearer "];
    let mut after_secret_flag = false;
    for a in args {
        let Some(s) = a.as_str() else {
            after_secret_flag = false;
            continue;
        };
        if PREFIXES.iter().any(|p| s.starts_with(p)) {
            return true;
        }
        if let Some((k, v)) = s.split_once('=') {
            if !v.is_empty() && secret_name(k, names) {
                return true;
            }
        }
        if after_secret_flag && !s.starts_with('-') {
            return true;
        }
        after_secret_flag = s.starts_with('-') && !s.contains('=') && secret_name(s, names);
    }
    false
}

pub struct Extract {
    pub content: String,
    pub count: usize,
    pub warnings: Vec<String>,
}

/// Backup: tira o bloco do arquivo de origem, redige segredos e ordena as chaves.
pub fn extract(source_text: &str, block: &JsonBlock) -> Result<Extract, String> {
    let root = object(source_text, &block.source)?;
    let mut servers = match root.get(&block.key) {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    let mut warnings = Vec::new();
    for (name, server) in servers.iter_mut() {
        let Value::Object(server) = server else { continue };
        for field in &block.redact_in {
            if let Some(Value::Object(map)) = server.get_mut(field) {
                for (k, v) in map.iter_mut() {
                    if secret_name(k, &block.redact_names) {
                        *v = Value::String(REDACTED.into());
                    }
                }
            }
        }
        if let Some(Value::Array(args)) = server.get("args") {
            if suspicious_args(args, &block.redact_names) {
                warnings.push(format!(
                    "{}: o servidor \"{name}\" parece ter um segredo em args — args NÃO é redigido; revise {} antes do commit",
                    block.key, block.mirror
                ));
            }
        }
    }
    let count = servers.len();
    Ok(Extract { content: pretty(&sorted(&Value::Object(servers)))?, count, warnings })
}

pub struct Merge {
    /// Novo conteúdo do arquivo local; `None` quando nada muda.
    pub content: Option<String>,
    /// Entradas do backup.
    pub names: Vec<String>,
    /// Entradas que ficaram com `<REDACTED>` e precisam ser preenchidas à mão.
    pub pending: Vec<String>,
}

/// Restore: mescla o bloco do backup no arquivo local. O backup prevalece por entrada,
/// entradas só locais são mantidas e `<REDACTED>` preserva o valor local.
pub fn merge(current_text: Option<&str>, backup_text: &str, block: &JsonBlock) -> Result<Merge, String> {
    let backup = object(backup_text, &block.mirror)?;
    let mut root = match current_text {
        Some(t) => object(t, &block.source)?,
        None => Map::new(),
    };
    let current = match root.get(&block.key) {
        Some(Value::Object(m)) => m.clone(),
        _ => Map::new(),
    };
    let mut merged = current.clone();
    for (name, server) in &backup {
        let mut server = server.clone();
        if let Value::Object(obj) = &mut server {
            for field in &block.redact_in {
                let Some(Value::Object(map)) = obj.get_mut(field) else { continue };
                for (k, v) in map.iter_mut() {
                    let local = current.get(name).and_then(|s| s.get(field)).and_then(|f| f.get(k));
                    if let (true, Some(local)) = (v.as_str() == Some(REDACTED), local) {
                        if !local.is_null() {
                            *v = local.clone();
                        }
                    }
                }
            }
        }
        merged.insert(name.clone(), server);
    }
    let pending = merged
        .iter()
        .filter(|(_, s)| {
            block.redact_in.iter().any(|f| {
                s.get(f).and_then(Value::as_object).is_some_and(|m| m.values().any(|v| v.as_str() == Some(REDACTED)))
            })
        })
        .map(|(n, _)| n.clone())
        .collect();
    let names = backup.keys().cloned().collect();
    let unchanged = backup.is_empty() || (merged == current && root.contains_key(&block.key));
    let content = if unchanged {
        None
    } else {
        root.insert(block.key.clone(), Value::Object(merged));
        Some(pretty(&Value::Object(root))?)
    };
    Ok(Merge { content, names, pending })
}
