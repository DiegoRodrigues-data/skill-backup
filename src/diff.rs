//! Diferença linha a linha de uma alteração, para a tela de revisão.
use crate::sync::{Change, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Same,
    Add,
    Del,
    /// Trecho igual omitido.
    Gap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub tag: Tag,
    pub text: String,
}

pub enum Preview {
    Text(Vec<Line>),
    Binary,
    TooBig,
}

const MAX_BYTES: usize = 1_000_000;
const MAX_CELLS: usize = 1_000_000;
const MAX_SHOWN: usize = 500;
const CONTEXT: usize = 3;

fn line(tag: Tag, text: &str) -> Line {
    let mut text: String = text.replace('\t', "    ");
    if text.chars().count() > 300 {
        text = text.chars().take(300).collect::<String>() + " …";
    }
    Line { tag, text }
}

/// Todas as linhas, marcadas. `None` quando o trecho diferente é grande demais.
fn full(old: &str, new: &str) -> Option<Vec<Line>> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (ma, mb) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let (n, m) = (ma.len(), mb.len());
    if n.saturating_mul(m) > MAX_CELLS {
        return None;
    }
    // Maior subsequência comum do miolo (o começo e o fim iguais já saíram).
    let w = m + 1;
    let mut t = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * w + j] = if ma[i] == mb[j] { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
        }
    }
    let mut out: Vec<Line> = a[..pre].iter().map(|l| line(Tag::Same, l)).collect();
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && ma[i] == mb[j] {
            out.push(line(Tag::Same, ma[i]));
            i += 1;
            j += 1;
        } else if i < n && (j == m || t[(i + 1) * w + j] >= t[i * w + j + 1]) {
            out.push(line(Tag::Del, ma[i]));
            i += 1;
        } else {
            out.push(line(Tag::Add, mb[j]));
            j += 1;
        }
    }
    out.extend(a[a.len() - suf..].iter().map(|l| line(Tag::Same, l)));
    Some(out)
}

fn gap(n: usize) -> Line {
    Line { tag: Tag::Gap, text: format!("⋯ {n} linha(s) igual(is)") }
}

/// Só os trechos alterados, com algumas linhas de contexto em volta.
pub fn lines(old: &str, new: &str) -> Option<Vec<Line>> {
    let all = full(old, new)?;
    let mut keep = vec![false; all.len()];
    for (i, l) in all.iter().enumerate() {
        if l.tag != Tag::Same {
            let (from, to) = (i.saturating_sub(CONTEXT), (i + CONTEXT + 1).min(all.len()));
            keep[from..to].iter_mut().for_each(|k| *k = true);
        }
    }
    let mut out = Vec::new();
    let mut skipped = 0;
    for (l, k) in all.into_iter().zip(keep) {
        if !k {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            out.push(gap(skipped));
            skipped = 0;
        }
        if out.len() >= MAX_SHOWN {
            out.push(Line { tag: Tag::Gap, text: "⋯ a lista continua (arquivo longo)".into() });
            return Some(out);
        }
        out.push(l);
    }
    if skipped > 0 && !out.is_empty() {
        out.push(gap(skipped));
    }
    Some(out)
}

fn text_of(bytes: Vec<u8>) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// O que a alteração faria: o destino atual contra o que será gravado.
pub fn preview(c: &Change) -> Preview {
    let old = std::fs::read(&c.dst).unwrap_or_default();
    let new = match &c.source {
        Some(Source::File(p)) => std::fs::read(p).unwrap_or_default(),
        Some(Source::Bytes(b)) => b.clone(),
        None => Vec::new(),
    };
    if old.len() > MAX_BYTES * 2 || new.len() > MAX_BYTES * 2 {
        return Preview::TooBig;
    }
    let (Some(old), Some(new)) = (text_of(old), text_of(new)) else { return Preview::Binary };
    match lines(&old, &new) {
        Some(l) => Preview::Text(l),
        None => Preview::TooBig,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(old: &str, new: &str) -> Vec<String> {
        lines(old, new)
            .unwrap()
            .into_iter()
            .map(|l| {
                let mark = match l.tag {
                    Tag::Same => ' ',
                    Tag::Add => '+',
                    Tag::Del => '-',
                    Tag::Gap => '@',
                };
                format!("{mark}{}", l.text)
            })
            .collect()
    }

    #[test]
    fn troca_no_meio_com_contexto() {
        let old: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let new = old.replace("l10\n", "dez\n");
        assert_eq!(
            show(&old, &new),
            ["@⋯ 6 linha(s) igual(is)", " l7", " l8", " l9", "-l10", "+dez", " l11", " l12", " l13", "@⋯ 7 linha(s) igual(is)"]
        );
    }

    #[test]
    fn arquivo_novo_e_removido() {
        assert_eq!(show("", "a\nb\n"), ["+a", "+b"]);
        assert_eq!(show("a\nb\n", ""), ["-a", "-b"]);
        assert!(show("igual\n", "igual\n").is_empty());
    }

    #[test]
    fn insercao_no_fim_e_no_comeco() {
        assert_eq!(show("a\nb\n", "a\nb\nc\n"), [" a", " b", "+c"]);
        assert_eq!(show("b\nc\n", "a\nb\nc\n"), ["+a", " b", " c"]);
    }
}
