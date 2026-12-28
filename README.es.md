[English](README.md) · [Русский](README.ru.md) · [简体中文](README.zh-CN.md) · **Español**

# Runekeeper

**Prueba mods de Elden Ring sin perder el control de tus partidas y archivos del juego.**

[![CI](https://github.com/n0bl3z/runekeeper/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/n0bl3z/runekeeper/actions/workflows/ci.yml)
![Linux x64](https://img.shields.io/badge/Linux-x64-2ea44f?logo=linux&logoColor=white)
![Windows](https://img.shields.io/badge/Windows-no%20build%20yet-lightgrey)
![Rust](https://img.shields.io/badge/Rust-1.100-b7410e?logo=rust&logoColor=white)
![Tauri](https://img.shields.io/badge/Tauri-2-24c8db?logo=tauri&logoColor=white)
![Svelte](https://img.shields.io/badge/Svelte-5-ff3e00?logo=svelte&logoColor=white)
![ME3](https://img.shields.io/badge/ME3-0.14.0-c9a24b)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue)](LICENSE)

Runekeeper es un gestor local de mods de Elden Ring para Linux, basado en [ME3](https://github.com/garyttierney/me3). Está pensado para una copia del juego instalada legalmente. El nombre es provisional.

> [!IMPORTANT]
> **Es una versión preliminar temprana.** Todo se ha probado solo con un juego, un Steam y unos mods de prueba. **Nunca se ha ejecutado con el juego real.** Por ahora la interfaz está **solo en ruso**.

![Pantalla principal de Runekeeper](docs/ui-screenshots/1586x992/home.jpg)

<sub>Todas las capturas muestran datos de demostración: los mods, cifras y versiones son inventados. Algunos botones tienen candado porque la función aún no está lista.</sub>

## Funciones

- **Encuentra el juego** en las bibliotecas de Steam, o usa la carpeta que indiques, y comprueba el entorno Proton o Wine.
- **Perfiles.** Cada uno tiene sus mods, orden de carga y partida. Cambiar no obliga a reinstalar.
- **Importación segura** desde ZIP, 7z o carpeta, con vista previa antes de instalar. Los RAR, archivos con contraseña o por partes se rechazan con una indicación.
- **Conflictos y dependencias.** Se muestran los archivos que se pisan; las dependencias son las relaciones que tú indicas.
- **Versiones y vuelta atrás** de un mod o de todo el conjunto, con verificación y reparación de archivos.
- **Diagnóstico (Mod Doctor)** reúne los problemas y exporta un informe sin datos personales.
- **Modo seguro** para localizar el mod que rompe el juego, sobre una copia del perfil con una partida de prueba.
- **Copias de partidas** con comprobación de integridad, fijado y restauración.
- **ME3 con un botón.** Se descarga una versión fijada y se comprueba su hash.

## Capturas

Datos de demostración.

### Mods y orden de carga

![Mods y orden de carga](docs/ui-screenshots/1586x992/mods.jpg)

### Diagnóstico

![Diagnóstico](docs/ui-screenshots/1586x992/doctor-warnings.jpg)

### Copias de partidas

![Copias de partidas](docs/ui-screenshots/1586x992/saves.jpg)

### Modo seguro

![Modo seguro](docs/ui-screenshots/1586x992/safe-mode-step.jpg)

## Qué está listo

«Listo» significa implementado y comprobado con datos de prueba, **no** con el juego real.

| Función | Estado |
|---|---|
| Detección del juego (Steam, bibliotecas extra, Proton, Wine) | Listo |
| Importar ZIP, 7z y carpetas | Listo |
| Perfiles, orden de carga, conflictos | Listo |
| Versiones, vuelta atrás, verificación | Listo |
| Diagnóstico, dependencias, modo seguro | Listo |
| Partidas separadas, copias, restauración | Listo |
| Borrado manual de entradas del historial | Listo |
| Arranque con Steam + Proton y regreso a Vanilla | Listo, sin verificar con el juego real |
| Arranque fuera de Steam con Wine ([detalles](docs/testing/C02.md)) | **Experimental** |
| Tus propias DLL proxy ([detalles](docs/testing/C04.md)) | **Experimental** |
| Mods grandes: importar y configurar | **Experimental**, arranque bloqueado |
| Descargas desde GitHub y Nexus Mods | Planeado |
| Exportar y compartir conjuntos | Planeado |
| Ajustes de Seamless Co-op | Planeado |
| Interfaz en inglés, instaladores, actualizaciones firmadas | Planeado |
| Compatibilidad con Windows y Steam Deck | Planeado |

## Plataformas

| Plataforma | Estado |
|---|---|
| Linux x64 | Plataforma principal. Se desarrolla en CachyOS; la ventana no se ha comprobado en otras distribuciones |
| Windows | Todavía no hay versión. La integración continua compila y pasa las pruebas, pero arrancar el juego, operar con partidas e instalar ME3 están bloqueados |
| SteamOS / Steam Deck | Sin verificar |

## Instalación

**Todavía no hay ninguna versión publicada.** La primera versión preliminar será **solo para Linux** (AppImage) y aparecerá en la [página de Releases](https://github.com/n0bl3z/runekeeper/releases). Hasta entonces, compila desde el código fuente (ver más abajo). Cuando esté disponible:

1. Descarga el AppImage.
2. Dale permiso de ejecución: `chmod +x Runekeeper*.AppImage`.
3. Ejecútalo. Si se queja de FUSE, añade `--appimage-extract-and-run`.

Necesitas Elden Ring instalado con Steam y Proton. No hay descarga para Windows.

## Primeros pasos

Los botones están en ruso, así que aquí se muestran sus textos.

1. Abre la aplicación. Buscará el juego; si no lo encuentra, indica la carpeta.
2. Elige el entorno de arranque y crea un perfil: **Создать профиль**.
3. Instala el motor: **Установить ME3…**.
4. Añade un mod: **Добавить мод**. Revisa la vista previa antes de instalar.
5. Abre **Диагностика** (diagnóstico) y corrige lo que indique.
6. Inicia Steam, pulsa **Играть** (jugar), elige la cuenta con tus partidas, acepta la copia de la partida y arranca.
7. Para jugar sin mods, usa el perfil Vanilla: el juego lo arranca Steam.

## Compilar desde el código

Necesitas Rust 1.100.1 (`rust-toolchain.toml`, rustup lo selecciona solo), Node 26.15.0 (`.node-version`), npm 12.2.3 y las [dependencias de sistema de Tauri 2](https://v2.tauri.app/start/prerequisites/) (WebKitGTK 4.1 en Linux).

```sh
git clone https://github.com/n0bl3z/runekeeper.git
cd runekeeper/apps/desktop
npm ci
npm run tauri dev                    # modo de desarrollo
npm run tauri build -- -- --locked   # binario de publicación: ../../target/release/runekeeper
```

Comprobaciones (`test:ui` requiere Chromium):

```sh
# apps/desktop
npm run lint && npm run check && npm test && npm run build && npm run test:ui
# raíz del repositorio (después de npm run build)
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Cómo se protegen tus partidas y archivos del juego

- **Arrancar con mods no modifica tu partida habitual `ER0000.sl2`.** El perfil usa su propia copia, y solo si lo aceptas.
- Las **copias** se verifican con SHA-256. Se guardan hasta 10 por perfil; las sobrantes solo se borran con tu permiso y las fijadas, nunca.
- **Restaurar** guarda antes una copia del estado actual y se rechaza con el juego abierto.
- Una partida con mods nunca vuelve sola a Vanilla.
- **No se modifican los archivos del juego.** La única excepción son las DLL proxy, experimentales: se colocan en la carpeta del juego para un arranque y se retiran después. La recuperación tras fallos aún se está corrigiendo, no confíes en ella. Mientras esas DLL estén ahí, no arranques el juego por separado desde Steam.
- Con mods se arranca mediante ME3 sin el juego en línea oficial. Esto **no** garantiza que no puedan sancionarte.

Ninguna herramienta sustituye tu propia copia de una partida importante. Hazla antes de la primera prueba.

## Mods grandes

Las grandes reformas (Reforged, The Convergence y otras) se pueden importar, reconocer, configurar y versionar. **Por ahora no se puede arrancar un conjunto con una base así**: no está demostrado que usen una partida aparte. No se han probado versiones reales ni se incluyen recetas.

## Organización del proyecto

La lógica está en crates de Rust; la interfaz en Svelte la llama mediante comandos de Tauri.

```
apps/desktop/src/          interfaz en Svelte 5
apps/desktop/src-tauri/    aplicación Tauri 2 y comandos
apps/desktop/e2e/          pruebas de interfaz y de extremo a extremo
crates/er-core/            modelos, reglas, dependencias, modo seguro
crates/er-storage/         SQLite y carpetas de la aplicación
crates/er-platform/        detección de Steam, Proton, Wine y el juego
crates/er-providers/       archivos comprimidos, importación, mods grandes
crates/er-launch/          sesiones, partidas, perfil de ME3
docs/                      requisitos, decisiones, informes de pruebas (en ruso)
```

## Hoja de ruta

| Etapa | Contenido | Estado |
|---|---|---|
| 0.0–0.1 | Experimentos y MVP: mods locales, perfiles, arranque | Listo con datos de prueba |
| 0.2 | Fiabilidad, Wine, modo seguro, DLL proxy, Flatpak/SteamOS | En curso |
| 0.3 | Fuentes: GitHub, Nexus Mods, instalación con dependencias | Planeado |
| 1.0 | Compartir conjuntos, Seamless Co-op, interfaz en inglés, Steam Deck, instaladores | Planeado |
| Más adelante | ME2 antiguo, más fuentes, combinar parámetros y textos del juego | Ideas |

## Cómo colaborar

Se agradecen issues y pull requests, sobre todo informes desde sistemas Linux reales (no adjuntes partidas ni rutas personales). Empieza por [AGENTS.md](AGENTS.md), [docs/SPEC.md](docs/SPEC.md), [docs/STATUS.md](docs/STATUS.md) y [docs/DESIGN.md](docs/DESIGN.md) (todos en ruso) y ejecuta las comprobaciones anteriores antes de enviar cambios.

## Agradecimientos

Runekeeper se apoya en [ME3](https://github.com/garyttierney/me3), de Gary Tierney y colaboradores, que es quien carga los mods. ¡Gracias!

## Licencia

El código se publica bajo la [licencia MIT](LICENSE). Las tipografías incluidas tienen aparte la licencia SIL OFL 1.1: [Noto Sans](apps/desktop/src/assets/fonts/NotoSans-OFL.txt) y [Source Serif 4](apps/desktop/src/assets/fonts/SourceSerif4-OFL.txt).

## Aviso

Este proyecto no está afiliado a FromSoftware ni a Bandai Namco, ni cuenta con su aprobación. Elden Ring es una marca de sus propietarios.
