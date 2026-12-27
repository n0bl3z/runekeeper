//! Заголовок PE32+ и VERSIONINFO. Каждое чтение проверяет границы: файл может быть повреждён.
//! `pelite` 0.10.0 не подошёл: на испорченном файле он нарушает правила безопасности памяти.

const AMD64: u16 = 0x8664;
const DLL: u16 = 0x2000;
const PE32_PLUS: u16 = 0x20B;
const RT_VERSION: u32 = 16;
const SUBDIR: u32 = 0x8000_0000;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct VersionInfo {
    pub file_version: Option<String>,
    pub product: Option<String>,
}

/// Смещение заголовка PE. Ошибка, если это не программа x64.
fn headers(bytes: &[u8]) -> Result<usize, String> {
    let pe = u32_at(bytes, 60).ok_or("файл слишком короткий")? as usize;
    if bytes.get(..2) != Some(b"MZ") || slice(bytes, pe, 4) != Some(b"PE\0\0") {
        return Err("нет сигнатуры PE".into());
    }
    let field = |offset: usize| {
        u16_at(bytes, pe.saturating_add(offset)).ok_or_else(|| "обрезан заголовок PE".to_owned())
    };
    let (machine, flags, magic) = (field(4)?, field(22)?, field(24)?);
    if machine != AMD64 || magic != PE32_PLUS || flags & DLL != 0 {
        return Err(format!(
            "Machine {machine:#06x}, Magic {magic:#06x}, Characteristics {flags:#06x}"
        ));
    }
    Ok(pe)
}

/// Метаданные программы x64. Без ресурса VERSIONINFO поля пусты.
pub(crate) fn version_info(bytes: &[u8]) -> Result<VersionInfo, String> {
    let pe = headers(bytes)?;
    Ok(version_resource(bytes, pe)
        .and_then(parse_version)
        .unwrap_or_default())
}

fn version_resource(bytes: &[u8], pe: usize) -> Option<&[u8]> {
    let optional = pe + 24;
    if u32_at(bytes, optional + 108)? < 3 {
        return None;
    }
    let sections = optional + u16_at(bytes, pe + 20)? as usize;
    let count = u16_at(bytes, pe + 6)? as usize;
    let offset = |rva: u32| {
        (0..count).find_map(|i| {
            let section = sections + i * 40;
            let inside = rva.checked_sub(u32_at(bytes, section + 12)?)?;
            let raw = u32_at(bytes, section + 20)? as usize;
            (inside < u32_at(bytes, section + 16)?).then(|| raw.checked_add(inside as usize))?
        })
    };
    let base = offset(u32_at(bytes, optional + 112 + 2 * 8)?)?;
    // Тип → имя → язык: берём первый вариант.
    let kind = entry(bytes, base, 0, Some(RT_VERSION))?;
    let name = entry(bytes, base, kind.checked_sub(SUBDIR)?, None)?;
    let data = entry(bytes, base, name.checked_sub(SUBDIR)?, None)?;
    let data = base.checked_add(data as usize)?;
    let size = u32_at(bytes, data.checked_add(4)?)? as usize;
    slice(bytes, offset(u32_at(bytes, data)?)?, size)
}

fn entry(bytes: &[u8], base: usize, dir: u32, id: Option<u32>) -> Option<u32> {
    let dir = base.checked_add(dir as usize)?;
    let named = u16_at(bytes, dir.checked_add(12)?)? as usize;
    let count = named + u16_at(bytes, dir.checked_add(14)?)? as usize;
    (0..count).find_map(|i| {
        let entry = dir.checked_add(16 + i * 8)?;
        let found = u32_at(bytes, entry)?;
        id.is_none_or(|id| id == found)
            .then(|| u32_at(bytes, entry.checked_add(4)?))?
    })
}

fn parse_version(info: &[u8]) -> Option<VersionInfo> {
    let root = nodes(info).next()?;
    let fixed = root.value;
    let file_version = (u32_at(fixed, 0) == Some(0xFEEF_04BD)).then(|| {
        let part = |offset| u16_at(fixed, offset);
        Some(format!(
            "{}.{}.{}.{}",
            part(10)?,
            part(8)?,
            part(14)?,
            part(12)?
        ))
    });
    let product = nodes(root.children)
        .filter(|node| node.key == "StringFileInfo")
        .flat_map(|node| nodes(node.children))
        .flat_map(|table| nodes(table.children))
        .find(|string| string.key == "ProductName")
        .map(|string| utf16z(string.value).0);
    Some(VersionInfo {
        file_version: file_version.flatten(),
        product,
    })
}

struct Node<'a> {
    key: String,
    value: &'a [u8],
    children: &'a [u8],
}

/// Соседние блоки VERSIONINFO. Повреждённый блок заканчивает перебор.
fn nodes(mut bytes: &[u8]) -> impl Iterator<Item = Node<'_>> {
    std::iter::from_fn(move || {
        let len = u16_at(bytes, 0)? as usize;
        let node = bytes.get(..len)?;
        let (key, key_len) = utf16z(node.get(6..)?);
        let value = node.get((6 + key_len).next_multiple_of(4)..).unwrap_or(&[]);
        let units = u16_at(node, 2)? as usize;
        let text = u16_at(node, 4)? == 1;
        let value_len = if text { units * 2 } else { units };
        bytes = bytes.get(len.next_multiple_of(4)..).unwrap_or(&[]);
        Some(Node {
            key,
            value: value.get(..value_len).unwrap_or(value),
            children: value.get(value_len.next_multiple_of(4)..).unwrap_or(&[]),
        })
    })
}

/// Строка до нуля и её длина в байтах вместе с нулём.
fn utf16z(bytes: &[u8]) -> (String, usize) {
    let units: Vec<u16> = bytes
        .as_chunks()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    (String::from_utf16_lossy(&units), units.len() * 2 + 2)
}

fn slice(bytes: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    bytes.get(offset..offset.checked_add(len)?)
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        slice(bytes, offset, 2)?.try_into().ok()?,
    ))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        slice(bytes, offset, 4)?.try_into().ok()?,
    ))
}
