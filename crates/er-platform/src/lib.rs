//! Поиск установок Elden Ring и сред запуска. Файлы игры, Steam и prefix только читаются.
mod discovery;
mod env;
mod files;
mod game;
mod pe;
mod runtime;
mod steam;
mod vdf;

pub use discovery::{
    Assessment, Discovery, SavedRuntime, add_manual, discover, refresh, save_runtime,
};
pub use env::{host_command, own_appimage};
pub use game::{Found, inspect};
pub use runtime::{FLATPAK, Prefix, Runner, check_wine, proton_label, wine_prefix, wine_runner};
pub use steam::{APP_ID, Sources, SteamClient};
