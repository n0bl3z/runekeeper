//! Меняем только диапазон значения, оставляя соседние байты авторскими.
use er_core::{
    Error, Result,
    managed::{AllowedValues, Scalar, Settings, invalid},
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Author,
    User,
    Mandatory,
}

#[derive(Debug, Serialize)]
pub struct Value {
    pub author: Scalar,
    pub effective: Scalar,
    pub source: Layer,
}

pub type Diff = BTreeMap<String, BTreeMap<String, Value>>;

fn sensitive(key: &str) -> bool {
    let name = key.to_ascii_lowercase().replace(['-', '_'], "");
    [
        "password",
        "passwd",
        "secret",
        "token",
        "apikey",
        "privatekey",
        "credential",
        "command",
        "executable",
        "script",
    ]
    .iter()
    .any(|s| name.contains(s))
}

fn safe_value(path: &str, key: &str, v: &Scalar) -> Result<()> {
    let safe = match v {
        Scalar::Float(n) => n.is_finite(),
        Scalar::Text(s) => {
            s.len() <= 1024
                && !s.chars().any(char::is_control)
                && !s.contains([';', '/', '\\', '\x60', '$', '|', '&', '<', '>'])
                && !s.contains("..")
                && (!path.to_ascii_lowercase().ends_with(".ini")
                    || (!s.contains(['"', '\'', '=']) && s.trim() == s))
        }
        _ => true,
    };
    if sensitive(key) || !safe {
        return Err(invalid(format!("Недопустимое значение {path} / {key}")));
    }
    Ok(())
}

pub(super) fn validate(settings: &Settings, allowed: &AllowedValues) -> Result<()> {
    for (path, keys) in allowed {
        for (key, list) in keys {
            let Some(first) = list.first() else {
                return Err(invalid(key));
            };
            for value in list {
                safe_value(path, key, value)?;
                if std::mem::discriminant(value) != std::mem::discriminant(first) {
                    return Err(invalid(key));
                }
            }
        }
    }
    for (path, keys) in settings {
        for (key, value) in keys {
            safe_value(path, key, value)?;
            if let Some(list) = allowed.get(path).and_then(|m| m.get(key))
                && !list.contains(value)
            {
                return Err(invalid(key));
            }
        }
    }
    Ok(())
}

struct Merge<'a> {
    path: &'a str,
    user: &'a Settings,
    required: &'a Settings,
    allowed: &'a AllowedValues,
    seen: BTreeSet<String>,
    values: BTreeMap<String, Value>,
}

impl Merge<'_> {
    fn key(&mut self, key: String, author: Scalar) -> Result<Scalar> {
        if !self.seen.insert(key.to_lowercase()) {
            return Err(invalid(format!("Повтор ключа {key}")));
        }
        if sensitive(&key) {
            return Ok(author);
        }
        let lookup =
            |settings: &Settings| settings.get(self.path).and_then(|s| s.get(&key)).cloned();
        let user = lookup(self.user);
        let mandatory = lookup(self.required);
        if let (Some(a), Some(b)) = (&user, &mandatory)
            && a != b
        {
            return Err(Error::new(
                "OVERHAUL_SETTING_CONFLICT",
                "Настройка противоречит требованию релиза",
                format!("{} / {key}", self.path),
                "Измените или снимите пользовательскую настройку",
            ));
        }
        let (effective, source) = if let Some(v) = mandatory {
            (v, Layer::Mandatory)
        } else if let Some(v) = user {
            (v, Layer::User)
        } else {
            (author.clone(), Layer::Author)
        };
        if std::mem::discriminant(&effective) != std::mem::discriminant(&author) {
            return Err(invalid(&key));
        }
        if let Some(list) = self.allowed.get(self.path).and_then(|m| m.get(&key))
            && !list.contains(&effective)
        {
            return Err(invalid(format!(
                "{} / {key}: значение не разрешено",
                self.path
            )));
        }
        self.values.insert(
            key,
            Value {
                author,
                effective: effective.clone(),
                source,
            },
        );
        Ok(effective)
    }

    fn table(
        &mut self,
        table: &dyn toml_edit::TableLike,
        prefix: &str,
        text: &str,
        edits: &mut Vec<(std::ops::Range<usize>, String)>,
    ) -> Result<()> {
        for (name, item) in table.iter() {
            let key = format!("{prefix}{name}");
            if let Some(child) = item.as_table_like() {
                self.table(child, &format!("{key}."), text, edits)?;
                continue;
            }
            use toml_edit::Value as V;
            let author = match item.as_value() {
                Some(V::Boolean(b)) => Scalar::Boolean(*b.value()),
                Some(V::Integer(n)) => Scalar::Integer(*n.value()),
                Some(V::Float(n)) if n.value().is_finite() => Scalar::Float(*n.value()),
                Some(V::String(s)) => Scalar::Text(s.value().clone()),
                _ => continue,
            };
            let value = self.key(key, author.clone())?;
            if value != author {
                let span = item.span().ok_or_else(|| invalid(self.path))?;
                let original = &text[span.clone()];
                let replacement = match value {
                    Scalar::Text(s) if original.starts_with('\'') && !s.contains('\'') => {
                        format!("'{s}'")
                    }
                    Scalar::Text(s) => serde_json::to_string(&s).map_err(invalid)?,
                    other => literal(other, original),
                };
                edits.push((span, replacement));
            }
        }
        Ok(())
    }

    fn toml(&mut self, text: &str) -> Result<String> {
        let doc = toml_edit::Document::parse(text).map_err(|_| invalid(self.path))?;
        let mut edits = vec![];
        self.table(doc.as_table(), "", text, &mut edits)?;
        edits.sort_by_key(|e| e.0.start);
        let mut result = String::new();
        let mut pos = 0;
        for (span, replacement) in edits {
            result.push_str(&text[pos..span.start]);
            result.push_str(&replacement);
            pos = span.end;
        }
        result.push_str(&text[pos..]);
        Ok(result)
    }

    fn ini(&mut self, text: &str) -> Result<String> {
        let mut prefix = String::new();
        let mut result = String::new();
        for line in text.split_inclusive('\n') {
            let entry = line.trim_start();
            if let Some((section, _)) = entry.strip_prefix('[').and_then(|s| s.split_once(']')) {
                prefix = format!("{}.", section.trim());
            } else if !entry.starts_with([';', '#'])
                && let Some((name, rhs)) = entry.split_once('=')
            {
                let key = format!("{prefix}{}", name.trim());
                let raw = rhs.trim_start_matches([' ', '\t']);
                let start = line.len() - raw.len();
                let (token, author, quote) = ini_token(raw);
                let value = self.key(key.clone(), author.clone())?;
                if value != author {
                    let mut replacement = literal(value.clone(), token);
                    if let Some(q) = quote {
                        replacement = format!("{q}{replacement}{q}");
                    }
                    // Не даём строке превратиться в число, комментарий или второй ключ.
                    let (parsed, decoded, _) = ini_token(&replacement);
                    if decoded != value || parsed != replacement {
                        return Err(invalid(&key));
                    }
                    result.push_str(&line[..start]);
                    result.push_str(&replacement);
                    if token.is_empty() && raw.starts_with(['#', ';']) {
                        result.push(' ');
                    }
                    result.push_str(&line[start + token.len()..]);
                    continue;
                }
            }
            result.push_str(line);
        }
        Ok(result)
    }
}

fn literal(value: Scalar, original: &str) -> String {
    match value {
        Scalar::Text(s) => s,
        Scalar::Integer(n) => n.to_string(),
        Scalar::Boolean(b) => b.to_string(),
        Scalar::Float(n) => {
            // Не округляем ради сохранения вида исходного числа.
            if let Some((_, fraction)) = original.split_once('.')
                && fraction.len() <= 17
                && fraction.bytes().all(|b| b.is_ascii_digit())
            {
                let fixed = format!("{:.*}", fraction.len(), n);
                if fixed.parse::<f64>() == Ok(n) {
                    return fixed;
                }
            }
            format!("{n:?}")
        }
    }
}

fn closing_quote(raw: &str, q: char) -> Option<usize> {
    let mut escaped = false;
    for (i, c) in raw.char_indices() {
        if !escaped && c == q {
            return Some(i);
        }
        escaped = !escaped && c == '\\';
    }
    None
}

fn ini_token(raw: &str) -> (&str, Scalar, Option<char>) {
    if let Some(q @ ('\'' | '"')) = raw.chars().next()
        && let Some(end) = closing_quote(&raw[1..], q)
    {
        return (
            &raw[..end + 2],
            Scalar::Text(raw[1..end + 1].into()),
            Some(q),
        );
    }
    if raw
        .strip_prefix('#')
        .is_some_and(|tail| tail.is_empty() || tail.starts_with(char::is_whitespace))
    {
        return ("", Scalar::Text(String::new()), None);
    }
    let end = raw
        .char_indices()
        .find(|&(i, c)| c == ';' || (c == '#' && i > 0 && raw[..i].ends_with(char::is_whitespace)))
        .map_or(raw.len(), |(i, _)| i);
    let token = raw[..end].trim_end();
    let value = if let Ok(b) = token.parse::<bool>() {
        Scalar::Boolean(b)
    } else if let Ok(n) = token.parse::<i64>() {
        Scalar::Integer(n)
    } else if let Ok(n) = token.parse::<f64>()
        && n.is_finite()
    {
        Scalar::Float(n)
    } else {
        Scalar::Text(token.into())
    };
    (token, value, None)
}

pub(super) fn render(
    path: &str,
    data: Vec<u8>,
    user: &Settings,
    required: &Settings,
    allowed: &AllowedValues,
    diff: &mut Diff,
) -> Result<Vec<u8>> {
    let mut merge = Merge {
        path,
        user,
        required,
        allowed,
        seen: BTreeSet::new(),
        values: BTreeMap::new(),
    };
    let original = std::str::from_utf8(&data).map_err(|_| invalid(path))?;
    let text = original.strip_prefix('\u{feff}').unwrap_or(original);
    let mut output = if path.to_ascii_lowercase().ends_with(".ini") {
        merge.ini(text)?
    } else {
        merge.toml(text)?
    };
    if original.len() != text.len() {
        output.insert(0, '\u{feff}');
    }
    if let Some(rules) = allowed.get(path)
        && rules.keys().any(|k| !merge.values.contains_key(k))
    {
        return Err(invalid("Ограничение для неизвестного ключа"));
    }
    for settings in [user, required] {
        if let Some(values) = settings.get(path) {
            for key in values.keys() {
                if !merge.values.contains_key(key) {
                    return Err(invalid(format!("{path}: нет поддерживаемого ключа {key}")));
                }
            }
        }
    }
    let changed = merge.values.values().any(|v| v.author != v.effective);
    diff.insert(path.into(), merge.values);
    Ok(if changed { output.into_bytes() } else { data })
}
