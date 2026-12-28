//! Меняем только уже существующие целочисленные и логические ключи.
use er_core::{
    Error, Result,
    managed::{Scalar, Settings, invalid},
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

struct Merge<'a> {
    path: &'a str,
    user: &'a Settings,
    required: &'a Settings,
    seen: BTreeSet<String>,
    values: BTreeMap<String, Value>,
}

impl Merge<'_> {
    fn key(&mut self, key: String, author: Scalar) -> Result<Scalar> {
        if !self.seen.insert(key.to_lowercase()) {
            return Err(invalid(format!("Повтор ключа {key}")));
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
                format!("{} / {key}: {a:?}, требуется {b:?}", self.path),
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

    fn table(&mut self, table: &mut toml::Table, prefix: &str) -> Result<()> {
        for (name, value) in table {
            let key = format!("{prefix}{name}");
            match value {
                toml::Value::Boolean(b) => {
                    if let Scalar::Boolean(v) = self.key(key, Scalar::Boolean(*b))? {
                        *b = v;
                    }
                }
                toml::Value::Integer(n) => {
                    if let Scalar::Integer(v) = self.key(key, Scalar::Integer(*n))? {
                        *n = v;
                    }
                }
                toml::Value::Table(t) => self.table(t, &format!("{key}."))?,
                _ => {}
            }
        }
        Ok(())
    }

    fn ini(&mut self, text: &str) -> Result<String> {
        let mut prefix = String::new();
        let mut result = String::new();
        for line in text.split_inclusive('\n') {
            let entry = line.trim();
            if entry.starts_with('[') && entry.ends_with(']') {
                prefix = format!("{}.", entry[1..entry.len() - 1].trim());
            } else if !entry.starts_with([';', '#'])
                && let Some((name, raw)) = entry.split_once('=')
            {
                let raw = raw.trim();
                let parsed = raw
                    .parse::<bool>()
                    .map(Scalar::Boolean)
                    .ok()
                    .or_else(|| raw.parse::<i64>().map(Scalar::Integer).ok());
                if let Some(author) = parsed {
                    let value = self.key(format!("{prefix}{}", name.trim()), author.clone())?;
                    if value != author {
                        let replacement = match value {
                            Scalar::Boolean(b) => b.to_string(),
                            Scalar::Integer(n) => n.to_string(),
                        };
                        let (left, right) = line.split_once('=').unwrap();
                        result
                            .push_str(&format!("{left}={}", right.replacen(raw, &replacement, 1)));
                        continue;
                    }
                }
            }
            result.push_str(line);
        }
        Ok(result)
    }
}

pub(super) fn render(
    path: &str,
    data: Vec<u8>,
    user: &Settings,
    required: &Settings,
    diff: &mut Diff,
) -> Result<Vec<u8>> {
    let mut merge = Merge {
        path,
        user,
        required,
        seen: BTreeSet::new(),
        values: BTreeMap::new(),
    };
    let text = std::str::from_utf8(&data).map_err(|_| invalid(path))?;
    let output = if path.to_ascii_lowercase().ends_with(".ini") {
        merge.ini(text)?
    } else {
        let mut table: toml::Table = toml::from_str(text).map_err(|_| invalid(path))?;
        merge.table(&mut table, "")?;
        toml::to_string(&table).map_err(invalid)?
    };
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
