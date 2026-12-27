//! Искусственные Steam и игра во временной папке.
// Каждый файл тестов использует только часть помощников.
#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use er_platform::Sources;
use tempfile::TempDir;

pub const AMD64: u16 = 0x8664;

pub struct Fixture {
    _dir: TempDir,
    pub root: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // Поиск возвращает реальные пути, а временная папка бывает ссылкой.
        let root = dunce::canonicalize(dir.path()).unwrap();
        Self { _dir: dir, root }
    }

    pub fn home(&self) -> PathBuf {
        self.root.join("Дом игрока")
    }

    pub fn steam(&self) -> PathBuf {
        self.home().join(".local/share/Steam")
    }

    pub fn sources(&self) -> Sources {
        Sources::linux(&self.home(), &self.home().join(".local/share"))
    }
}

pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.as_ref().parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// Клиент Steam со списком библиотек. Папки библиотек создаёт `game` или тест.
pub fn steam(dir: &Path, libraries: &[&Path]) {
    let mut text = String::from("\"libraryfolders\"\n{\n");
    for (i, library) in libraries.iter().enumerate() {
        let path = library.to_str().unwrap().replace('\\', "\\\\");
        text += &format!("\"{i}\" {{ \"path\" \"{path}\" \"apps\" {{ \"1245620\" \"1\" }} }}\n");
    }
    write(dir.join("steamapps/libraryfolders.vdf"), text + "}\n");
}

pub fn game(library: &Path) -> PathBuf {
    write(
        library.join("steamapps/appmanifest_1245620.acf"),
        acf("ELDEN RING", 4),
    );
    let root = library.join("steamapps/common/ELDEN RING/Game");
    game_files(&root);
    root
}

pub fn acf(dir: &str, flags: u32) -> String {
    format!(
        "\"AppState\" {{ \"appid\" \"1245620\" \"installdir\" \"{dir}\" \"StateFlags\" \"{flags}\" }}"
    )
}

pub fn game_files(root: &Path) {
    write(
        root.join("eldenring.exe"),
        exe(AMD64, "ELDEN RING™", [2, 7, 0, 1]),
    );
    write(root.join("regulation.bin"), "regulation");
    write(root.join("oo2core_6_win64.dll"), "");
    for i in 0..4 {
        write(root.join(format!("Data{i}.bdt")), "");
        write(root.join(format!("Data{i}.bhd")), "");
    }
}

pub fn prefix(library: &Path, id: &str, game_data: bool) -> PathBuf {
    let dir = library.join("steamapps/compatdata").join(id);
    write(dir.join("version"), "11.0-100\n");
    let users = dir.join("pfx/drive_c/users/steamuser/AppData/Roaming");
    fs::create_dir_all(if game_data {
        users.join("EldenRing")
    } else {
        users
    })
    .unwrap();
    dir.join("pfx")
}

pub fn proton(dir: &Path, version: &str) -> PathBuf {
    write(dir.join("proton"), "");
    write(dir.join("version"), format!("1795447021 {version}\n"));
    write(
        dir.join("toolmanifest.vdf"),
        r#""manifest" { "version" "2" "require_tool_appid" "4183110" }"#,
    );
    dir.join("proton")
}

/// Минимальный PE32+ с ресурсом VERSIONINFO. Кода внутри нет.
pub fn exe(machine: u16, product: &str, version: [u16; 4]) -> Vec<u8> {
    const RVA: u32 = 0x1000;
    let string = node("ProductName", &utf16(product), 1, &[]);
    let table = node("040904b0", &[], 1, &string);
    let strings = node("StringFileInfo", &[], 1, &table);
    let [major, minor, patch, build] = version;
    let fixed: Vec<u8> = [
        0xFEEF_04BD,
        0x1_0000,
        u32::from(major) << 16 | u32::from(minor),
        u32::from(patch) << 16 | u32::from(build),
    ]
    .into_iter()
    .chain([0; 9])
    .flat_map(u32::to_le_bytes)
    .collect();
    let info = node("VS_VERSION_INFO", &fixed, 0, &strings);

    let mut rsrc = Vec::new();
    for (id, next) in [(16, 0x8000_0018), (1, 0x8000_0030), (1033, 0x48)] {
        rsrc.extend([0; 12]);
        put16(&mut rsrc, &[0, 1]);
        put32(&mut rsrc, &[id, next]);
    }
    put32(&mut rsrc, &[RVA + 0x58, info.len() as u32, 0, 0]);
    rsrc.extend(info);
    rsrc.resize(rsrc.len().next_multiple_of(0x200), 0);
    let size = rsrc.len() as u32;

    let mut pe = b"MZ".to_vec();
    pe.resize(60, 0);
    put32(&mut pe, &[64]);
    pe.extend(b"PE\0\0");
    put16(&mut pe, &[machine, 1]);
    put32(&mut pe, &[0, 0, 0]);
    put16(&mut pe, &[240, 0x22]);
    let optional = pe.len();
    put16(&mut pe, &[0x20B, 0]);
    put32(&mut pe, &[0, size, 0, 0, RVA]);
    pe.extend(0x1_4000_0000u64.to_le_bytes());
    put32(&mut pe, &[0x1000, 0x200]);
    put16(&mut pe, &[6, 0, 0, 0, 6, 0]);
    put32(&mut pe, &[0, 0x3000, 0x200, 0]);
    put16(&mut pe, &[2, 0]);
    pe.extend([0; 32]);
    put32(&mut pe, &[0, 16, 0, 0, 0, 0, RVA, size]);
    pe.resize(optional + 240, 0);
    pe.extend(b".rsrc\0\0\0");
    put32(&mut pe, &[size, RVA, size, 0x200, 0, 0, 0, 0x4000_0040]);
    pe.resize(0x200, 0);
    pe.extend(rsrc);
    pe
}

fn node(key: &str, value: &[u8], kind: u16, children: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let units = if kind == 1 {
        value.len() / 2
    } else {
        value.len()
    };
    put16(&mut out, &[0, units as u16, kind]);
    out.extend(utf16(key));
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend(value);
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend(children);
    let len = out.len() as u16;
    out[..2].copy_from_slice(&len.to_le_bytes());
    out
}

fn utf16(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain([0]);
    units.flat_map(u16::to_le_bytes).collect()
}

fn put16(out: &mut Vec<u8>, values: &[u16]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn put32(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}
