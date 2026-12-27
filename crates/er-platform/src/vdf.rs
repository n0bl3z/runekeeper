//! Текстовый VDF/ACF Steam: только чтение.

const MAX_DEPTH: usize = 64;

#[derive(Debug, PartialEq)]
pub(crate) enum Value {
    Text(String),
    Map(Vec<(String, Value)>),
}

impl Value {
    pub fn entries(&self) -> &[(String, Value)] {
        match self {
            Self::Text(_) => &[],
            Self::Map(entries) => entries,
        }
    }

    /// Steam не различает регистр ключей.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries()
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Self::Text(text) => Some(text),
            Self::Map(_) => None,
        }
    }
}

enum Token {
    Text(String),
    Open,
    Close,
}

/// Повреждённый или обрезанный файл — ошибка, а не частичный результат.
pub(crate) fn parse(bytes: &[u8]) -> Result<Value, String> {
    // shortcut: путь не в UTF-8 исказится и попадёт в недоступные библиотеки, разбирать байты, если встретится.
    let text = String::from_utf8_lossy(bytes);
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut stack: Vec<(String, Vec<(String, Value)>)> = Vec::new();
    let mut current = Vec::new();
    let mut key: Option<String> = None;
    while let Some(token) = next_token(&mut chars)? {
        match (token, key.take()) {
            (Token::Text(text), None) => key = Some(text),
            (Token::Text(text), Some(name)) => current.push((name, Value::Text(text))),
            (Token::Open, Some(name)) => {
                if stack.len() == MAX_DEPTH {
                    return Err("слишком большая вложенность".into());
                }
                stack.push((name, std::mem::take(&mut current)));
            }
            (Token::Close, None) => {
                let (name, parent) = stack.pop().ok_or("лишняя закрывающая скобка")?;
                let map = Value::Map(std::mem::replace(&mut current, parent));
                current.push((name, map));
            }
            (Token::Open, None) => return Err("блок без имени".into()),
            (Token::Close, Some(name)) => return Err(format!("нет значения у ключа {name:?}")),
        }
    }
    if key.is_some() || !stack.is_empty() {
        return Err("файл обрывается".into());
    }
    Ok(Value::Map(current))
}

fn next_token(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Result<Option<Token>, String> {
    loop {
        let Some(first) = chars.next() else {
            return Ok(None);
        };
        match first {
            c if c.is_whitespace() => {}
            '/' if chars.peek() == Some(&'/') => {
                chars.by_ref().find(|c| *c == '\n');
            }
            // Условие вида [$WIN32] на результат не влияет.
            '[' => {
                chars.by_ref().find(|c| *c == ']');
            }
            '{' => return Ok(Some(Token::Open)),
            '}' => return Ok(Some(Token::Close)),
            '"' => return quoted(chars).map(Some),
            c => {
                let mut text = String::from(c);
                while let Some(c) =
                    chars.next_if(|c| !c.is_whitespace() && !matches!(c, '{' | '}' | '"'))
                {
                    text.push(c);
                }
                return Ok(Some(Token::Text(text)));
            }
        }
    }
}

fn quoted(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Result<Token, String> {
    let mut text = String::new();
    loop {
        match chars.next().ok_or("незакрытая кавычка")? {
            '"' => return Ok(Token::Text(text)),
            '\\' => match chars.next().ok_or("незакрытая кавычка")? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                c @ ('\\' | '"') => text.push(c),
                c => text.extend(['\\', c]),
            },
            c => text.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_escapes_comments_conditions_and_bare_words() {
        let doc = parse(
            "\u{feff}// шапка\r\n\"Root\" { \"Path\" \"C:\\\\Игры \\\"1\\\"\" [$WIN32]\n bare { k v } }"
                .as_bytes(),
        )
        .unwrap();
        let root = doc.get("root").unwrap();
        assert_eq!(root.text("path"), Some(r#"C:\Игры "1""#));
        assert_eq!(root.get("bare").unwrap().text("k"), Some("v"));
        assert_eq!(parse(b"").unwrap(), Value::Map(vec![]));
    }

    #[test]
    fn rejects_broken_files() {
        for text in [
            "\"a\" {",
            "\"a\" }",
            "}",
            "{ }",
            "\"a\"",
            "\"a\" { \"b\" }",
            "\"a\" \"b",
            "\"a\" \"b\\",
        ] {
            assert!(parse(text.as_bytes()).is_err(), "{text}");
        }
        assert!(parse("a {".repeat(100_000).as_bytes()).is_err());
        assert!(parse(&[0; 64]).is_err());
    }
}
