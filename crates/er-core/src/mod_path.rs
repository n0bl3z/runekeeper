use std::collections::HashMap;

use crate::{Error, ModFile, Result};

fn is_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let stem = stem.to_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    ["COM", "LPT"]
        .iter()
        .filter_map(|prefix| stem.strip_prefix(prefix))
        .any(|n| {
            let mut n = n.chars();
            matches!(n.next(), Some('1'..='9' | '¹' | '²' | '³')) && n.next().is_none()
        })
}

/// Проверяет относительный путь с разделителем `/` и возвращает ключ для сравнения без учёта регистра.
/// Отклоняет выход из корня и имена, которые Windows не создаст или прочитает иначе.
pub fn normalized_key(path: &str) -> Result<String> {
    let bad_part = |part: &str| {
        matches!(part, "" | "." | "..")
            || part.ends_with(['.', ' '])
            || part
                .chars()
                .any(|c| c.is_control() || r#"\<>:"|?*"#.contains(c))
            || is_reserved(part)
    };
    if path.split('/').any(bad_part) {
        return Err(Error::new(
            "INVALID_MOD_PATH",
            "Недопустимый путь файла мода",
            path,
            "Проверьте архив: нужны относительные пути без выхода из папки и имена, допустимые в Windows",
        ));
    }
    // Посимвольно через верхний регистр: Σ, σ и ς дают один ключ, как в NTFS.
    Ok(path
        .chars()
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect())
}

/// Ключи файлов в том же порядке. Два файла с одним ключом — ошибка, а не перезапись.
pub fn index_files(files: &[ModFile]) -> Result<Vec<String>> {
    let mut seen = HashMap::with_capacity(files.len());
    let mut keys = Vec::with_capacity(files.len());
    for file in files {
        let key = normalized_key(&file.managed_path)?;
        if let Some(other) = seen.insert(key.clone(), &file.managed_path) {
            return Err(Error::new(
                "MOD_FILE_COLLISION",
                "Два файла мода совпадают без учёта регистра",
                format!("{other} / {}", file.managed_path),
                "Выберите, какой из файлов оставить",
            ));
        }
        keys.push(key);
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FileRole, Sha256};

    #[test]
    fn key_ignores_case_and_keeps_unicode() {
        for (a, b) in [
            ("Package/Parts/AM_M.dcx", "package/parts/am_m.DCX"),
            ("natives/Свет.dll", "NATIVES/СВЕТ.DLL"),
            ("ΟΔΟΣ", "οδος"),
        ] {
            assert_eq!(normalized_key(a).unwrap(), normalized_key(b).unwrap());
        }
        for ok in ["console.txt", "COM10", "試験/файл с пробелом", "..a"] {
            normalized_key(ok).unwrap();
        }
    }

    #[test]
    fn rejects_dangerous_paths() {
        for bad in [
            "", "/a", "a/", "a//b", "../a", "a/../b", "./a", r"a\b", "C:/a", "a:b", "a.", "a ",
            "nul", "Con.txt", "aux .x", "lpt1.dll", "com²", "a\0b", "a?",
        ] {
            let error = normalized_key(bad).expect_err(bad);
            assert_eq!(error.code, "INVALID_MOD_PATH");
        }
    }

    #[test]
    fn index_reports_collision() {
        let file = |path: &str| ModFile {
            original_path: path.into(),
            managed_path: path.into(),
            content_hash: Sha256::of(b""),
            size: 0,
            role: FileRole::Package,
        };
        assert_eq!(index_files(&[file("A"), file("b")]).unwrap(), ["a", "b"]);
        let error = index_files(&[file("A"), file("a")]).unwrap_err();
        assert_eq!(error.code, "MOD_FILE_COLLISION");
        assert_eq!(error.detail, "A / a");
    }
}
