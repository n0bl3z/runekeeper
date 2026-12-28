#!/usr/bin/env python3
"""Gate MVP: release-сборка под Xvfb на искусственной игре. Настоящие Steam, игра и сеть недостижимы:
приложение работает в bwrap без домашней папки, с отдельными /proc и сетью.

    npm run tauri build -- -- --locked
    python3 e2e/gate.py --me3 <официальный me3-linux-amd64.tar.gz 0.14.0> [--appimage <файл.AppImage>] [gate|failures|outside|proton|overhaul|versions|import|safemode|proxy|ownproxy|mcp|close|hang] [--shots папка]

Архив ME3 отдаёт местный сервер с именем github.com. После установки bin/me3 заменяется скриптом.
Нужны bwrap, Xvfb, xdotool, dbus-run-session, openssl, ImageMagick и python-gobject с Atspi.
"""
import argparse, hashlib, json, os, shutil, signal, socket, sqlite3, ssl, stat, subprocess, sys, tempfile, threading, time, uuid
from pathlib import Path

STEAM_ID = "76561198000012345"
PROXY = 8443
HOSTS = ["github.com", "release-assets.githubusercontent.com"]
FAKE = """#!/bin/bash
[ "$1" = --version ] && { echo "me3 0.14.0"; exit 0; }
ctl="@CTL@"
env > "$ctl/childenv"
# Настоящий proton — скрипт Python: с чужим PYTHONHOME он падает ещё до запуска.
python3 -c "" || exit 1
printf '%s\\n' "$0" "$@" > "$ctl/argv"
echo "аккаунт 76561198000012345, папка $HOME"
[ -e "$ctl/fail" ] && { echo "поддельный отказ"; exit 3; }
exe="$(cat "$ctl/exe")"
( cd "$(dirname "$exe")" && exec -a "Z:${exe//\\//\\\\}" /bin/bash "$ctl/game.sh" "$ctl" ) &
wait $!
"""
# Имя сейва и моды игра берёт из профиля ME3. Мод из ctl/culprit её ломает: это видно по коду выхода.
GAME = """profile="$(grep '\\.me3$' "$1/argv" | tail -1)"
profile="${profile#Z:}"
save="$(sed -n 's/^savefile = "\\(.*\\)"$/\\1/p' "$profile" 2>/dev/null)"
code=0
[ -e "$1/culprit" ] && grep -qF "$(cat "$1/culprit")" "$profile" && code=1
for ((i = 0; i < 3000; i++)); do [ -e "$1/stop" ] && break; sleep 0.05; done
[ -n "$save" ] && [ -e "@SAVES@/$save" ] && printf PROGRESS > "@SAVES@/$save"
echo $code > "$1/result"
exit $code
"""


# Что человек сам выставил до запуска AppImage: дочерним процессам это достаётся без изменений.
OWN = {"XDG_DATA_DIRS": "/usr/local/share:/usr/share", "LD_LIBRARY_PATH": "/opt/own/lib"}
# Их подставляют AppRun и apprun-hooks; у человека в песочнице их нет.
INJECTED = ["APPDIR", "APPIMAGE", "ARGV0", "OWD", "PYTHONHOME", "PYTHONPATH", "PYTHONDONTWRITEBYTECODE", "PERLLIB",
            "GSETTINGS_SCHEMA_DIR", "QT_PLUGIN_PATH", "GST_PLUGIN_SYSTEM_PATH", "GST_PLUGIN_SYSTEM_PATH_1_0",
            "GI_TYPELIB_PATH", "GIO_MODULE_DIR", "GTK_DATA_PREFIX", "GTK_THEME", "GTK_EXE_PREFIX", "GTK_PATH",
            "GTK_IM_MODULE_FILE"]


def write(path, text, mode=0o644):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    path.chmod(mode)


def host(args):
    """Готовит фикстуру и запускает этот же файл внутри песочницы."""
    repo = Path(__file__).resolve().parents[3]
    binary = repo / "target/release/runekeeper"
    image = args.appimage and args.appimage.resolve()
    root = Path(tempfile.mkdtemp(prefix="rk-gate-"))
    try:
        env = {**os.environ, "RUNEKEEPER_FIXTURE": str(root)}
        subprocess.run(
            ["cargo", "test", "-j", "4", "-q", "--locked", "-p", "runekeeper", "write_fixture", "--", "--ignored"],
            cwd=repo, env=env, check=True, stdout=subprocess.DEVNULL)
        steam = root / "home/.local/share/Steam"
        ctl = root / "ctl"
        saves = steam / "steamapps/compatdata/1245620/pfx/drive_c/users/steamuser/AppData/Roaming/EldenRing" / STEAM_ID
        write(saves / "ER0000.sl2", "VANILLA")
        write(ctl / "exe", str(steam / "steamapps/common/ELDEN RING/Game/eldenring.exe"))
        write(ctl / "game.sh", GAME.replace("@SAVES@", str(saves)))
        write(ctl / "fake", FAKE.replace("@CTL@", str(ctl)), 0o755)
        shutil.copy(ctl / "fake", steam / "steam.sh")
        shutil.copy(args.me3, root / "me3.tar.gz")
        certificate(root)
        home = root / "home"
        if image:
            # FUSE в песочнице нет: распаковываем, AppRun и apprun-hooks отрабатывают как обычно.
            subprocess.run([image, "--appimage-extract"], cwd=root, check=True, stdout=subprocess.DEVNULL)
        box = ["bwrap", "--unshare-all", "--die-with-parent",
               "--ro-bind", "/usr", "/usr", "--symlink", "usr/bin", "/bin", "--symlink", "usr/bin", "/sbin",
               "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib", "/lib64", "--ro-bind", "/etc", "/etc",
               "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run", "--dir", "/tmp/run",
               "--dir", "/tmp/.X11-unix", "--tmpfs", "/var",
               "--tmpfs", "/usr/share/steam", "--tmpfs", "/usr/lib/steam", "--ro-bind", "/dev/null", "/usr/bin/steam",
               "--bind", str(root), str(root), *([] if image else ["--ro-bind", str(binary), "/app/runekeeper"]),
               "--ro-bind", str(Path(__file__).resolve()), "/app/gate.py", "--chdir", str(home), "--clearenv"]
        settings = {
            "HOME": home, "PATH": "/usr/bin", "LANG": "C.UTF-8", "DISPLAY": ":7",
            "XDG_RUNTIME_DIR": "/tmp/run", "XDG_DATA_HOME": home / ".local/share",
            "XDG_CONFIG_HOME": home / ".config", "XDG_CACHE_HOME": home / ".cache",
            "SSL_CERT_FILE": root / "ca.pem", "GDK_BACKEND": "x11", "LIBGL_ALWAYS_SOFTWARE": "1",
            "WEBKIT_DISABLE_DMABUF_RENDERER": "1", "GTK_USE_PORTAL": "0",
        }
        if image:
            # Переменные среды выполнения AppImage и «свои» значения человека, которые надо сохранить.
            app = root / "squashfs-root"
            settings |= {**OWN, "RK_APPDIR": app, "APPDIR": app, "APPIMAGE": image, "ARGV0": image, "OWD": home}
        for name, value in settings.items():
            box += ["--setenv", name, str(value)]
        run = ["dbus-run-session", "--", "python3", "-I", "/app/gate.py", "--inside", str(root), args.scenario]
        code = subprocess.run(box + run).returncode
        if args.shots and (root / "shots").exists():
            shutil.copytree(root / "shots", args.shots, dirs_exist_ok=True)
        return code
    finally:
        shutil.rmtree(root, ignore_errors=True)


def certificate(root):
    names = ",".join(f"DNS:{h}" for h in HOSTS)
    new = ["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2"]
    quiet = {"check": True, "stderr": subprocess.DEVNULL}
    subprocess.run(new + ["-keyout", root / "ca.key", "-out", root / "ca.pem", "-subj", "/CN=gate"], **quiet)
    subprocess.run(new + ["-keyout", root / "tls.key", "-out", root / "tls.pem", "-subj", "/CN=github.com",
                          "-CA", root / "ca.pem", "-CAkey", root / "ca.key", "-addext", f"subjectAltName={names}",
                          "-addext", "basicConstraints=critical,CA:FALSE"], **quiet)


# ---------------------------------------------------------------- внутри песочницы


class Github:
    """Местный прокси вместо github.com: перенаправляет на хранилище, как настоящий сайт. TLS
    подписан сертификатом фикстуры, приложение проверяет его обычным образом."""

    def __init__(self, root):
        self.body, self.requests = (root / "me3.tar.gz").read_bytes(), []
        self.tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.tls.load_cert_chain(root / "tls.pem", root / "tls.key")
        listener = socket.create_server(("127.0.0.1", PROXY))
        threading.Thread(target=self.serve, args=(listener,), daemon=True).start()

    def serve(self, listener):
        while True:
            client, _ = listener.accept()
            threading.Thread(target=self.answer, args=(client,), daemon=True).start()

    @staticmethod
    def head(client):
        data = b""
        while b"\r\n\r\n" not in data:
            part = client.recv(4096)
            if not part:
                return None
            data += part
        return data.decode().split("\r\n")[0].split(" ")

    def answer(self, client):
        method, target, _ = self.head(client)
        assert method == "CONNECT", method
        name = target.split(":")[0]
        client.sendall(b"HTTP/1.1 200 OK\r\n\r\n")
        with self.tls.wrap_socket(client, server_side=True) as client:
            if not self.head(client):
                return
            self.requests.append(name)
            if name == HOSTS[0]:
                to = f"https://{HOSTS[1]}/asset?sig=secret-token"
                client.sendall(f"HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n".encode())
            else:
                client.sendall(f"HTTP/1.1 200 OK\r\nContent-Length: {len(self.body)}\r\n\r\n".encode())
                client.sendall(self.body)


class Window:
    """Приложение глазами экранного диктора: элементы ищутся по роли и имени, нажимает мышь."""

    def __init__(self, root):
        import gi
        gi.require_version("Atspi", "2.0")
        from gi.repository import Atspi
        self.atspi, self.root, self.app, self.shots = Atspi, root, None, 0
        self.log = open(root / "app.log", "ab")

    def start(self, proxy=True):
        """Без прокси у приложения нет никакой сети: в песочнице только lo."""
        extra = {"HTTPS_PROXY": f"http://127.0.0.1:{PROXY}"} if proxy else {}
        app = os.environ.get("RK_APPDIR")
        program = f"{app}/AppRun" if app else "/app/runekeeper"
        self.app = subprocess.Popen([program], env={**os.environ, **extra}, stdout=self.log, stderr=self.log)

    def crash(self):
        self.app.send_signal(signal.SIGKILL)
        self.app.wait()
        time.sleep(1)

    def nodes(self):
        def walk(node, depth=0):
            if node is None or depth > 60:
                return
            yield node
            try:
                count = node.get_child_count()
            except Exception:
                return
            for i in range(count):
                try:
                    child = node.get_child_at_index(i)
                except Exception:
                    continue
                yield from walk(child, depth + 1)
        desktop = self.atspi.get_desktop(0)
        for i in range(desktop.get_child_count()):
            yield from walk(desktop.get_child_at_index(i))

    def describe(self, node):
        name, text = node.get_name() or "", ""
        try:
            if node.is_text():
                text = self.atspi.Text.get_text(node, 0, -1) or ""
        except Exception:
            pass
        return node.get_role_name(), name, text.replace("\ufffc", "").strip()

    def text(self):
        out = []
        for node in self.nodes():
            try:
                _, name, text = self.describe(node)
            except Exception:
                continue
            out += [name, text]
        return "\n".join(filter(None, out))

    def see(self, part, timeout=25):
        end = time.time() + timeout
        while time.time() < end:
            if part in self.text():
                return
            if self.app.poll() is not None:
                break
            time.sleep(0.2)
        for node in list(self.nodes()):  # код ошибки спрятан в раскрывающемся блоке
            if self.describe(node)[1] == "Подробности":
                box = node.get_extents(self.atspi.CoordType.SCREEN)
                subprocess.run(["xdotool", "mousemove", str(box.x + 9), str(box.y + 9), "click", "1"])
                time.sleep(0.5)
                break
        self.shot("fail")
        raise AssertionError(f"нет текста «{part}»\n--- на экране:\n{self.text()[:4000]}")

    def gone(self, part, timeout=40):
        end = time.time() + timeout
        while part in self.text():
            if time.time() > end:
                self.shot("fail")
                raise AssertionError(f"не исчез текст «{part}»")
            time.sleep(0.2)

    def find(self, name, roles, last=False):
        best = None
        for node in self.nodes():
            try:
                role, label, text = self.describe(node)
                if role not in roles or name not in (label or text):
                    continue
                states = node.get_state_set()
                # Прокрученное за край прокрутит scroll_to.
                if not states.contains(self.atspi.StateType.VISIBLE):
                    continue
                if not states.contains(self.atspi.StateType.ENABLED):
                    continue
            except Exception:
                continue
            if not last:
                return node
            best = node
        return best

    BUTTON = ("button", "push button", "link", "menu item", "toggle button", "page tab")

    def click(self, name, roles=BUTTON, timeout=20, last=False):
        end = time.time() + timeout
        while time.time() < end:
            node = self.find(name, roles, last)
            if node:
                try:
                    node.scroll_to(self.atspi.ScrollType.ANYWHERE)
                    time.sleep(0.15)
                    box = node.get_extents(self.atspi.CoordType.SCREEN)
                except Exception:
                    continue
                if box.width > 0:
                    x, y = box.x + box.width // 2, box.y + box.height // 2
                    subprocess.run(["xdotool", "mousemove", str(x), str(y), "click", "1"], check=True)
                    time.sleep(0.4)
                    return
            time.sleep(0.2)
        self.shot("fail")
        raise AssertionError(f"нет доступной кнопки «{name}»\n--- на экране:\n{self.text()[:4000]}")

    def check(self, name):
        self.click(name, ("check box", "switch", "toggle button"))

    def choose(self, label, key="Down"):
        """Выбор в списке с клавиатуры, как это делает человек без мыши."""
        self.click(label, ("combo box",))
        self.keys(key, "Return")
        time.sleep(0.5)

    def keys(self, *keys):
        for key in keys:
            subprocess.run(["xdotool", "key", key], check=True)
            time.sleep(0.12)

    def type(self, text):
        # Для кириллицы xdotool переназначает клавишу на каждую букву и под нагрузкой их теряет.
        for _ in range(5):
            subprocess.run(["xdotool", "type", "--delay", "15", text], check=True)
            time.sleep(0.3)
            if any((role, value) == ("entry", text) for role, _, value in map(self.describe, self.nodes())):
                return
            self.keys("ctrl+a")
        raise AssertionError(f"не набран текст «{text}»")

    def save_as(self, path):
        """Системный диалог сохранения: папка и имя вставляются одним путём."""
        self.see("File Chooser Widget")
        focused = self.atspi.StateType.FOCUSED
        for _ in range(20):
            time.sleep(0.2)
            fields = [n for n in self.nodes() if n.is_editable_text() and n.get_state_set().contains(focused)]
            if fields and self.atspi.EditableText.set_text_contents(fields[-1], str(path)):
                break
        else:
            raise AssertionError("нет поля имени в диалоге сохранения")
        self.keys("Return")
        time.sleep(1)
        assert "File Chooser Widget" not in self.text(), "диалог сохранения не закрылся"

    def pick(self, path, next_dialog=None):
        """Системный диалог GTK."""
        self.see("File Chooser Widget")
        # Из списка недавних папку по пути не выбрать.
        self.click("Home", ("label", "list item"))
        self.keys("ctrl+l")
        # Набор по буквам портит автодополнение GTK, поэтому путь вставляется целиком.
        focused = self.atspi.StateType.FOCUSED
        for _ in range(20):
            time.sleep(0.2)
            fields = [n for n in self.nodes() if n.is_editable_text() and n.get_state_set().contains(focused)]
            if fields and self.atspi.EditableText.set_text_contents(fields[-1], str(path)):
                break
        else:
            raise AssertionError("нет поля для пути в диалоге выбора")
        self.keys("End")
        # Без оконного менеджера диалог шире экрана, поэтому кнопка нажимается не мышью. Для папки
        # она включается после Enter: первый принимает путь, следующий подтверждает выбор.
        for _ in range(6):
            time.sleep(0.5)
            if next_dialog and next_dialog in self.text():
                return
            if "File Chooser Widget" not in self.text():
                return
            node = self.find("Open", ("button", "push button"))
            node.do_action(0) if node else self.keys("Return")
        raise AssertionError("диалог выбора не закрылся")

    def quiet(self):
        """Уведомления висят 6 с и закрывают нижний правый угол, а дерево доступности их не показывает."""
        time.sleep(6.5)

    def shot(self, name):
        self.shots += 1
        folder = self.root / "shots"
        folder.mkdir(exist_ok=True)
        subprocess.run(["import", "-window", "root", folder / f"{self.shots:02}-{name}.png"])


def tree(folder):
    return {str(p.relative_to(folder)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(folder.rglob("*")) if p.is_file()}


class Gate:
    def __init__(self, root):
        self.root, self.ctl = root, root / "ctl"
        self.steam = root / "home/.local/share/Steam"
        self.data = root / "home/.local/share/runekeeper"
        self.saves = next(self.steam.glob("steamapps/compatdata/1245620/pfx/**/EldenRing")) / STEAM_ID
        self.before = tree(self.steam)
        self.win = Window(root)
        self.began = time.time()

    def ok(self, text):
        print(f"[{time.time() - self.began:5.1f} с] {text}", flush=True)

    def isolation(self):
        """Настоящих Steam, домашней папки и сети здесь нет."""
        assert not Path("/home").exists() and not Path("/root").exists()
        names = [p.read_bytes().split(b"\0")[0].decode(errors="replace") for p in Path("/proc").glob("[0-9]*/cmdline")]
        assert not any("steam" in n.lower() for n in names), names
        links = Path("/proc/net/dev").read_text().splitlines()[2:]
        assert [line.split(":")[0].strip() for line in links] == ["lo"], links
        for name, value in os.environ.items():
            if name.startswith(("STEAM", "WINE", "PROTON")):
                raise AssertionError(f"лишняя переменная {name}={value}")
        assert not os.access("/usr/bin/steam", os.X_OK) and not list(Path("/usr/lib/steam").glob("*"))
        self.ok("песочница: нет домашней папки, чужих процессов, сети и переменных Steam")

    def profile(self, name, vanilla=False):
        win = self.win
        win.click("Профили")
        win.click("Создать профиль")
        win.see("Шаблон задаёт назначение")
        win.type(name)
        if vanilla:
            win.check("Отдельное сохранение")
            win.see("это Vanilla")
        win.click("Создать профиль", last=True)
        win.see(f"Действия: {name}")

    def first_profile(self, proxy=True):
        win = self.win
        win.start(proxy)
        win.see("Где установлена игра?", 40)
        win.see("ELDEN RING")
        win.click("ELDEN RING", ("radio button",))
        win.click("Далее")
        win.see("Чем запускать?")
        win.see("Proton")
        win.click("Далее")
        win.see("Назовите первый профиль")
        win.click("Создать профиль")
        win.see("Активный профиль")
        self.ok("первый запуск: игра и среда выбраны, пустой профиль создан")

    def open_engine(self):
        self.win.click("Настройки")
        self.win.click("Установить ME3…")
        self.win.see("SHA-256")

    def swap_engine(self):
        """Дальше роль ME3 играет скрипт."""
        folder = self.data / "tools/me3/0.14.0/linux-amd64/bin"
        assert (folder / "me3").stat().st_mode & stat.S_IXUSR
        shutil.copy(self.ctl / "fake", folder / "me3")

    def install_engine(self):
        github = Github(self.root)
        self.open_engine()
        assert not github.requests, "загрузка началась без нажатия"
        self.win.click("Скачать и установить")
        self.win.see("Версия ME3: 0.14.0", 40)
        assert github.requests == HOSTS, github.requests
        self.swap_engine()
        self.ok("ME3 установлен только после нажатия: github.com → хранилище, хеш из ADR совпал")

    def play(self, copy=False):
        win = self.win
        (self.ctl / "stop").unlink(missing_ok=True)
        win.click("Главная")
        win.click("Играть")
        win.see("План запуска")
        if copy:
            win.see("Выберите аккаунт, которым играете")
            win.choose("Аккаунт с сохранениями")
            win.check("Создать для профиля отдельную копию")
        win.see("Команда запуска")
        win.check("Я прочитал предупреждения")
        win.shot("plan")
        win.click("Запустить игру")

    LIVE = "нельзя менять, пока сессия не завершится"

    def running(self):
        self.win.see(self.LIVE, 30)

    def stop(self):
        (self.ctl / "stop").touch()

    def finished(self):
        self.win.gone(self.LIVE)
        last = max((self.data / "logs").glob("session-*.jsonl"), key=lambda p: p.stat().st_mtime)
        states = [json.loads(x) for x in last.read_text().splitlines()]
        states = [x["session"]["status"] for x in states if x["event"] == "state"]
        assert states[-1] == "completed", states

    def until(self, what, condition, timeout=20):
        end = time.time() + timeout
        while not condition():
            if time.time() > end:
                self.win.shot("fail")
                raise AssertionError(what)
            time.sleep(0.1)

    def own(self):
        [save] = self.saves.glob("rk-*.sl2")
        return save

    def child_env(self):
        """Дочерний процесс получает среду человека, а не AppImage."""
        app = os.environ.get("RK_APPDIR")
        if not app:
            return
        env = dict(line.split("=", 1) for line in (self.ctl / "childenv").read_text().splitlines() if "=" in line)
        leaked = {k: v for k, v in env.items() if app in v or k in INJECTED}
        assert not leaked, f"в дочерний процесс попала среда AppImage: {leaked}"
        assert {k: env.get(k) for k in OWN} == OWN and env["PATH"] == "/usr/bin", env
        self.ok("AppImage: в среде дочернего процесса нет его путей, свои значения сохранены")

    def originals(self):
        now = tree(self.steam)
        changed = {k for k in self.before if now.get(k) != self.before[k]}
        extra = {Path(k).name for k in now if k not in self.before}
        assert not changed, changed
        assert all(n.startswith("rk-") for n in extra), extra
        self.ok(f"исходные файлы совпали по SHA-256: {len(self.before)}, новые только rk-*.sl2")

    def private(self):
        shown = self.win.text()
        assert STEAM_ID not in shown and "acct-" not in shown, "номер аккаунта на экране"
        for log in (self.data / "logs").glob("*"):
            text = log.read_text()
            assert STEAM_ID not in text and str(self.root) not in text, log


def scenario_gate(g):
    win = g.win
    g.first_profile()
    g.install_engine()

    win.click("Обзор модов")
    win.click("Выбрать архив")
    win.pick(g.root / "first.zip")
    win.see("Пересечения с профилем")
    win.click("Установить", last=True)
    win.see("1 мод")
    win.see("first")
    g.ok("мод установлен из ZIP через системный диалог")

    g.play(copy=True)
    g.running()
    argv = (g.ctl / "argv").read_text()
    assert "me3" in argv and "launch" in argv and "--online=false" in argv, argv
    win.click("Профили")
    win.see("Изменения откроются, когда игра закроется")
    win.shot("locked")
    g.stop()
    g.finished()
    assert g.own().read_text() == "PROGRESS"
    g.ok("игра с модом: план, согласие на копию, профиль закрыт на время сессии, выход")

    win.click("Диагностика")
    win.click("Среда запуска")
    win.click("Показать лог")
    win.see("аккаунт <account>")
    g.private()
    win.shot("log")
    win.keys("Escape")
    g.ok("лог показан, номера аккаунта и путей в нём нет")

    win.click("Сохранения")
    win.see("Копия обычного сохранения")
    win.see("Проверена")
    g.private()
    win.shot("saves")
    # Нижняя копия — обычный сейв, снятый до первого запуска.
    win.click("Восстановить…", last=True)
    win.see("Перед заменой Runekeeper сохранит текущее")
    win.click("Восстановить копию")
    g.until("сейв не восстановлен", lambda: g.own().read_text() == "VANILLA")
    win.gone("Восстановить копию")
    copies = [p.read_text() for p in g.data.glob("profiles/*/backups/*/*") if p.suffix == ".sl2"]
    assert copies.count("PROGRESS") >= 1 and "VANILLA" in copies, copies
    g.ok("копия проверена и восстановлена, прежнее состояние сохранено отдельно")

    g.profile("Обычная игра", vanilla=True)
    win.click("Действия: Обычная игра")
    win.click("Сделать активным")
    time.sleep(1)
    win.click("Главная")
    win.click("Играть")
    win.choose("Аккаунт с сохранениями")
    win.see("Запуск обычной игры через Steam")
    win.check("Я прочитал предупреждения")
    (g.ctl / "stop").unlink()
    win.click("Запустить игру")
    g.running()
    g.child_env()
    argv = (g.ctl / "argv").read_text().split("\n")
    assert argv[0].endswith("/Steam/steam.sh") and argv[1:3] == ["-applaunch", "1245620"], argv
    g.stop()
    g.finished()
    g.ok("возврат в Vanilla: Steam без ME3")


def scenario_failures(g):
    win = g.win
    g.first_profile(proxy=False)
    g.open_engine()
    win.click("Скачать и установить")
    win.see("нет связи с GitHub", 40)
    win.shot("offline")
    assert not (g.data / "tools/me3").exists()
    g.ok("без сети: понятный отказ, ничего не установлено")
    win.crash()
    win.start()
    win.see("Активный профиль", 40)
    github = Github(g.root)
    g.open_engine()
    good, github.body = github.body, github.body[:-1] + bytes([github.body[-1] ^ 1])
    win.click("Скачать и установить")
    win.see("не совпал с проверенным выпуском", 40)
    assert "secret-token" not in win.text()
    assert not (g.data / "tools/me3").exists()
    assert not list((g.root / "home/.cache").rglob("me3-*")), "остался непроверенный файл"
    win.shot("hash")
    g.ok("неверный хеш: файл удалён, ничего не установлено")
    github.body = good
    win.click("Скачать и установить")
    win.see("Версия ME3: 0.14.0", 40)
    g.swap_engine()

    (g.ctl / "fail").touch()
    g.play(copy=True)
    win.see("Игра не запустилась. Откройте журнал", 40)
    win.see("войдите в аккаунт с игрой")
    win.click("Показать лог")
    win.see("поддельный отказ")
    win.shot("launch-failed")
    win.keys("Escape")
    (g.ctl / "fail").unlink()
    g.ok("отказ запуска виден вместе с логом")

    g.play()
    g.running()
    win.crash()
    win.start()
    g.running()
    g.stop()
    g.finished()
    assert g.own().read_text() == "PROGRESS"
    g.ok("приложение убито во время игры: после старта сессия продолжена и завершена")

    g.play()
    g.running()
    win.crash()
    g.stop()
    time.sleep(1)
    win.start()
    win.see("Активный профиль", 40)
    g.finished()
    g.ok("игра закрылась, пока приложения не было: сессия завершена при старте")

    g.play()
    g.running()
    away = g.saves.with_name("away")
    g.saves.rename(away)
    g.stop()
    win.see("Восстановление сессии", 40)
    win.see("Папка с сохранениями недоступна")
    win.shot("recovery")
    away.rename(g.saves)
    win.click("Повторить восстановление")
    win.see("Активный профиль", 40)
    g.ok("копию после игры сделать нельзя: экран восстановления, повтор завершает сессию")


def scenario_proton(g):
    """Два Proton, два префикса, игра только вне Steam. Никаких настоящих EXE."""
    win = g.win
    apps = g.steam / "steamapps"
    (apps / "appmanifest_1245620.acf").unlink()
    pfx = apps / "compatdata/3000000000/pfx"
    pfx.parent.mkdir()
    (apps / "compatdata/1245620/pfx").rename(pfx)
    empty = apps / "compatdata/1245620/pfx"
    saves = Path("drive_c/users/steamuser/AppData/Roaming/EldenRing") / STEAM_ID
    (empty / saves.parent).mkdir(parents=True)
    for prefix in (pfx, empty):
        write(prefix / "system.reg", "WINE REGISTRY Version 2\n#arch=win64\n")
        write(prefix / "user.reg", "WINE REGISTRY Version 2\n")
        (prefix / "dosdevices").mkdir()
        (prefix / "dosdevices/c:").symlink_to(prefix / "drive_c")
        (prefix / "dosdevices/z:").symlink_to("/")
    shortcuts = g.steam / "userdata/1/config/shortcuts.vdf"
    shortcuts.parent.mkdir(parents=True)
    shortcuts.write_bytes(b"\0shortcuts\0\0000\0\2appid\0" + (3000000000).to_bytes(4, "little")
                          + b"\1AppName\0Test Shortcut\0\10\10\10")
    runner = apps / "common/Proton Test/proton"
    write(runner.parent / "toolmanifest.vdf", '"manifest" { "version" "2" }')
    write(pfx.parent / "config_info", f"11.0-100\n{runner.parent}/files/lib/\n")
    write(runner, FAKE.replace("@CTL@", str(g.ctl)).replace("printf ",
          'printf "%s\\n" "$STEAM_COMPAT_DATA_PATH" "$STEAM_COMPAT_CLIENT_INSTALL_PATH" '
          '"$STEAM_COMPAT_INSTALL_PATH" > "$ctl/compat"\n'
          'echo "$WINEDLLOVERRIDES $DXVK_LOG_LEVEL" > "$ctl/env"\nprintf ', 1), 0o755)
    write(apps / "common/Proton 9.0/proton", "#!/bin/sh\nexit 1", 0o755)
    write(g.ctl / "exe", str(g.root / "manual/Game/eldenring.exe"))
    g.before = tree(g.steam)
    win.start()
    win.see("Где установлена игра?", 40)
    win.click("Указать папку игры")
    win.pick(g.root / "manual/Game")
    win.see("ELDEN RING (вручную)")
    win.click("Далее")
    win.see("Для копии нужно")
    win.see("Test Shortcut")
    win.see("с сейвом Elden Ring")
    win.see("сохранить профиль с неподготовленной средой нельзя")
    win.shot("proton")
    win.click("Создать копию и выбрать")
    win.see("Windows ME3 · копия")
    [copy] = g.data.glob("proton-*/pfx")
    assert (copy / "dosdevices/c:").resolve() == copy / "drive_c"
    assert (copy / "dosdevices/z:").resolve() == Path("/")
    g.saves = copy / saves
    write(g.ctl / "game.sh", GAME.replace("@SAVES@", str(g.saves)))
    win.click("Далее")
    win.click("Создать профиль")
    win.see("Активный профиль")
    scenario_proxy(g, proton=True)
    argv = (g.ctl / "argv").read_text().splitlines()
    assert argv[:2] == [str(runner), "run"] and argv[2].endswith("/bin/win64/me3.exe"), argv
    assert "Z:" + (g.ctl / "exe").read_text() in argv and "--steam-dir" not in argv
    assert (g.ctl / "compat").read_text().splitlines() == [
        str(copy.parent), str(g.steam), str(g.root / "manual/Game")]
    assert tree(g.steam) == g.before
    assert g.own().read_text() == "PROGRESS" and (g.saves / "ER0000.sl2").read_text() == "VANILLA"
    win.click("Сохранения")
    win.see("Копия обычного сохранения")
    win.see("Проверена")
    g.ok("Proton вне Steam: копия, Windows ME3, исходный префикс цел, проверенные копии сейва")


def scenario_proxy(g, proton=False):
    import zipfile

    win = g.win
    if not proton:
        g.first_profile()
    game = Path((g.ctl / "exe").read_text()).parent
    before = tree(game)
    files = {"dxgi.dll": b"fake graphics plugin", "screen.ini": b"quality=2"}
    recipe = {
        "requiresGameRoot": True,
        "files": {k: hashlib.sha256(v).hexdigest() for k, v in files.items()},
        "environment": {"WINEDLLOVERRIDES": "dxgi=n,b", "DXVK_LOG_LEVEL": "warn"},
    }
    archive = g.root / "graphics.zip"
    with zipfile.ZipFile(archive, "w") as z:
        for name, contents in files.items():
            z.writestr(name, contents)
        z.writestr("runekeeper-proxy.json", json.dumps(recipe))
    fake = g.ctl / "fake"
    write(fake, fake.read_text().replace(
        "printf ", 'echo "$WINEDLLOVERRIDES $DXVK_LOG_LEVEL" > "$ctl/env"\nprintf ', 1), 0o755)
    g.install_engine()
    win.click("Обзор модов")
    win.click("Выбрать архив")
    win.pick(archive)
    win.choose("Папка с DLL")
    win.see("Пересечения с профилем")
    win.click("Установить", last=True)
    win.see("1 мод")
    win.click("Диагностика")
    win.click("Проверить папку игры")
    win.click("Главная")
    win.click("Играть")
    win.choose("Аккаунт с сохранениями")
    win.check("Создать для профиля отдельную копию")
    win.see("Команда запуска")
    win.check("Временно разместить proxy-DLL")
    win.see("Временные файлы в папке игры")
    win.see("screen.ini")
    win.see("dxgi.dll")
    assert tree(game) == before
    win.check("Я прочитал предупреждения")
    win.click("Запустить игру")
    g.running()
    win.see("Временные файлы в папке игры")
    if proton:
        g.child_env()
    assert (g.ctl / "env").read_text().strip() == "dxgi=n,b warn"
    win.crash()
    win.start()
    g.running()
    win.see("Временные файлы в папке игры")
    for name, contents in files.items():
        assert (game / name).read_bytes() == contents
    g.stop()
    g.finished()
    assert tree(game) == before
    g.ok("proxy: согласие, рецепт, окружение, перезапуск при живой игре, восстановление по хешам")

    if proton:
        return

    def play(saved):
        (g.ctl / "stop").unlink(missing_ok=True)
        win.click("Главная")
        win.click("Играть")
        win.see("Команда запуска")
        win.check("Временно разместить proxy-DLL")
        win.see("Временные файлы в папке игры")
        assert ("Ваши настройки с прошлой игры" in win.text()) == saved
        win.check("Я прочитал предупреждения")
        win.click("Запустить игру")
        g.running()

    # Плагин сохранил настройки: папка чистая без вопросов, следующий запуск ставит их снова.
    play(saved=False)
    (game / "screen.ini").write_bytes(b"quality=9")
    g.stop()
    g.finished()
    assert tree(game) == before
    play(saved=True)
    assert (game / "screen.ini").read_bytes() == b"quality=9"
    g.ok("proxy: настройки, изменённые во время игры, сохранены для профиля и поставлены снова")

    # Изменённая DLL ждёт решения человека. Остальное убрано, экран называет папку и файл.
    (game / "dxgi.dll").write_bytes(b"changed")
    g.stop()
    win.see("В папке игры остались временные файлы", 40)
    assert str(game) in win.text() and "Файлы игры не затронуты" not in win.text()
    assert not (game / "screen.ini").exists()
    win.shot("proxy-recovery")
    win.click("Оставить файлы и закрыть…")
    win.see("Оставить файлы в папке игры?")
    win.click("Оставить и закрыть сессию")
    win.see("Активный профиль", 40)
    assert (game / "dxgi.dll").read_bytes() == b"changed"
    (game / "dxgi.dll").unlink()
    assert tree(game) == before
    g.ok("proxy: изменённая DLL не тронута, сессия закрыта по решению человека")


def scenario_ownproxy(g):
    win = g.win
    g.first_profile()
    g.profile("Ваниль", vanilla=True)
    game = Path((g.ctl / "exe").read_text()).parent
    before = tree(game)
    fake = g.ctl / "fake"
    write(fake, fake.read_text().replace(
        "printf ", 'echo "[$WINEDLLOVERRIDES]" > "$ctl/env"\nprintf ', 1), 0o755)
    g.install_engine()

    def ask():
        (g.ctl / "stop").unlink(missing_ok=True)
        win.click("Главная")
        win.click("Играть")
        win.see("Команда запуска")

    def play():
        win.check("Я прочитал предупреждения")
        win.click("Запустить игру")
        g.running()

    # Чужая DLL: согласие, память о нём и новый вопрос после изменения.
    foreign = game / "winmm.dll"
    foreign.write_bytes(b"foreign")
    win.click("Главная")
    win.click("Играть")
    win.choose("Аккаунт с сохранениями")
    win.check("Создать для профиля отдельную копию")
    win.see("В папке игры лежат посторонние DLL")
    win.see("Генерация кадров может конфликтовать с ME3")
    win.check("Я прочитал предупреждения")
    assert not win.find("Запустить игру", win.BUTTON), "запуск открыт без согласия"
    win.check("Всё равно запустить")
    win.check("Запомнить для профиля")
    win.shot("foreign")
    win.click("Запустить игру")
    g.running()
    assert (g.ctl / "env").read_text().strip() == "[]"
    g.stop()
    g.finished()
    ask()
    play()
    g.stop()
    g.finished()
    foreign.write_bytes(b"updated")
    ask()
    win.check("Я прочитал предупреждения")
    assert not win.find("Запустить игру", win.BUTTON), "новый состав принят без вопроса"
    win.keys("Escape")
    win.click("Профили")
    win.click("Ваниль")
    win.click("Играть")
    win.see("Vanilla закрыта")
    win.keys("Escape")
    assert foreign.read_bytes() == b"updated"
    foreign.unlink()
    assert tree(game) == before
    g.ok("чужая DLL: согласие, память, новый вопрос после изменения, Vanilla закрыта, файл не тронут")

    # Своя DLL с папкой, без рецепта.
    source = g.root / "graphics"
    write(source / "dxgi.dll", "own proxy")
    write(source / "effects/sub/tone.fx", "effect")
    win.click("Настройки")
    win.click("Добавить DLL…")
    win.click("Выбрать DLL…")
    win.pick(source / "dxgi.dll")
    win.see("не похож на 64-битную DLL")
    win.click("Добавить папку")
    win.pick(source / "effects")
    win.see("effects/")
    win.check("Я доверяю этой DLL")
    win.shot("own-proxy")
    win.click("Сохранить DLL")
    win.see("Имя в папке игры: dxgi.dll")
    assert tree(game) == before
    ask()
    assert "Временные файлы в папке игры" not in win.text(), "своя DLL включена сама"
    win.keys("Escape")
    win.click("Настройки")
    win.check("Включить «dxgi»")
    ask()
    win.see("Временные файлы в папке игры")
    play()
    assert (g.ctl / "env").read_text().strip() == "[dxgi=n,b]"
    assert (game / "dxgi.dll").read_text() == "own proxy"
    assert (game / "effects/sub/tone.fx").read_text() == "effect"
    win.crash()
    win.start()
    g.running()
    g.stop()
    g.finished()
    assert tree(game) == before and not (game / "effects").exists()
    g.ok("своя DLL: добавлена в настройках, включена в профиле, размещена и убрана после перезапуска")

    [stored] = (g.data / "proxies").glob("*/*/files/dxgi.dll")
    stored.write_text("own proxy 2")
    win.click("Главная")
    win.click("Настройки")
    win.see("Файлы в хранилище изменились")
    win.click("Принять новую версию")
    win.gone("Файлы в хранилище изменились")
    ask()
    play()
    assert (game / "dxgi.dll").read_text() == "own proxy 2"
    g.stop()
    g.finished()
    assert tree(game) == before
    g.ok("своя DLL: новая версия в хранилище принята человеком и запущена")


def scenario_outside(g):
    win = g.win
    g.first_profile()
    g.install_engine()
    win.click("Указать папку")
    win.pick(g.root / "manual/Game")
    win.see("ELDEN RING (вручную)")
    win.click("Главная")
    # Названия одинаковые, поэтому порядок в списке задаёт случайный UUID.
    for key in ("Up", "Down"):
        win.choose("Установка", key)
        time.sleep(1.5)
        if "Настроить Wine для профиля" in win.text():
            break
    win.see("Настроить Wine для профиля")
    win.shot("outside-steam")
    # Установки, runner и данные префикса находятся только в корне песочницы.
    prefix = g.root / "Отдельный префикс"
    saves = prefix / "drive_c/users/Guest/AppData/Roaming/EldenRing" / STEAM_ID
    write(saves / "ER0000.sl2", "WINE-ORIGINAL")
    write(prefix / "system.reg", "WINE REGISTRY Version 2\n#arch=win64\n")
    write(prefix / "user.reg", "WINE REGISTRY Version 2\n")
    (prefix / "dosdevices").mkdir()
    (prefix / "dosdevices/c:").symlink_to("../drive_c")
    (prefix / "dosdevices/z:").symlink_to("/")
    write(g.ctl / "exe", str(g.root / "manual/Game/eldenring.exe"))
    write(g.ctl / "game.sh", GAME.replace("@SAVES@", str(saves)))
    runner = g.root / "Proton/files/bin/wine"
    write(runner, FAKE.replace("@CTL@", str(g.ctl)).replace(
        'printf ', 'echo "$WINEPREFIX" > "$ctl/prefix"\nprintf ', 1), 0o755)
    # Исключаем даже библиотеку фикстуры при повторном поиске.
    hidden = g.root / "hidden"
    g.steam.rename(hidden)
    win.click("Настроить Wine для профиля")
    win.pick(runner, "Выберите префикс")
    win.pick(prefix)
    win.see("Экспериментально")
    win.see("Играть")
    g.play(copy=True)
    g.running()
    g.child_env()
    argv = (g.ctl / "argv").read_text().splitlines()
    assert argv[0] == str(runner) and argv[1].endswith("/win64/me3.exe"), argv
    assert "--steam-dir" not in argv and "--online=false" in argv
    assert "--skip-steam-init=true" in argv and "Z:" + (g.ctl / "exe").read_text() in argv
    assert (g.ctl / "prefix").read_text().strip() == str(prefix)
    [own] = saves.glob("rk-*.sl2")
    assert own.read_text() == "WINE-ORIGINAL"
    win.crash()
    win.start()
    g.running()
    g.stop()
    g.finished()
    assert own.read_text() == "PROGRESS"
    assert (saves / "ER0000.sl2").read_text() == "WINE-ORIGINAL"

    # Вторая игра закрывается с исключением Wine. Код запуска остаётся нулевым.
    foreign = g.root / "manual/Game/winmm.dll"
    write(foreign, "foreign")
    game = g.ctl / "game.sh"
    write(game, "printf '\\033[32mHost successfully attached\\033[0m\\n"
          "01ac:err:seh:NtRaiseException Unhandled exception code c0000409 flags 1\\n' >&2\n"
          + game.read_text())
    (g.ctl / "stop").unlink()
    win.click("Главная")
    win.click("Играть")
    win.see("DXVK и VKD3D-Proton")
    win.see("даже при пустом профиле")
    win.see("winmm.dll")
    win.check("Всё равно запустить")
    win.check("Я прочитал предупреждения")
    win.click("Запустить игру")
    g.running()
    g.stop()
    win.gone(g.LIVE)
    win.see("Игра закрылась сразу после запуска")
    win.see("0xC0000409")
    win.see("Код выхода программы запуска — 0")
    win.see("Host successfully attached")
    win.see("загрузчики — winmm.dll")
    win.shot("exception")
    win.click("Показать лог")
    win.see("Unhandled exception code c0000409")
    assert "[32mHost" not in win.text()
    win.keys("Escape")
    assert foreign.read_text() == "foreign"
    g.ok("исключение Wine при коде 0 видно на главной и в журнале, чужой загрузчик сохранён")
    assert tree(hidden) == g.before
    hidden.rename(g.steam)
    win.click("Сохранения")
    win.see("Копия обычного сохранения")
    win.see("Проверена")
    g.ok("вне Steam: выбран Wine, Windows ME3 и префикс, скопирован верный сейв, сессия пережила перезапуск")


ENTRY = ("entry", "text", "text box")


def wizard(g, button, path, version=None):
    """От системного диалога до шага «Состав»."""
    win = g.win
    win.click("Обзор модов")
    win.click(button)
    win.pick(path)
    win.see("Шаг 1 из 4")
    if version:
        win.click("Точная версия релиза", ENTRY)
        win.type(version)
    win.click("Далее")
    win.see("Шаг 2 из 4")


def finish(g, name):
    """Требования, предпросмотр и подтверждение."""
    win = g.win
    win.click("Далее")
    win.see("Шаг 3 из 4")
    win.click("Далее")
    win.see("Шаг 4 из 4")
    win.see("Отдельное сохранение не подтверждено")
    assert not win.find("Создать сборку", win.BUTTON), "сборка доступна без подтверждения"
    win.check("Это большой мод")
    win.shot("overhaul-plan")
    win.click("Создать сборку", last=True)
    win.see(f"Действия: {name}", 40)
    win.see("Основа сборки")


def builds(g):
    """Сборки из БД: профиль → (мод, версия, стратегия)."""
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        return {name: rest for name, *rest in db.execute(
            "SELECT p.name, m.name, v.version_label, p.launch_strategy_kind FROM profiles p"
            " JOIN mod_versions v ON v.id = p.overhaul_base_version_id JOIN mods m ON m.id = v.mod_id")}


def scenario_overhaul(g):
    win = g.win
    g.first_profile()
    wizard(g, "Выбрать архив мода", g.root / "duskfall.zip", "1.0")
    win.see("профиль ME3")
    finish(g, "duskfall")
    g.ok("первый большой мод: ZIP, профиль автора, отдельная сборка")

    source = g.root / "hollow-crown"
    before = tree(source)
    wizard(g, "Выбрать папку мода", source, "r7")
    win.see("Состав незнакомый")
    win.click("Убрать из сборки: release/extra")
    win.click("Добавить в сборку: release/extra")
    win.check("Обязательный компонент: release/bin/hollow.dll")
    win.shot("overhaul-parts")
    finish(g, "hollow-crown")
    g.ok("незнакомый большой мод: папка, ручная разметка, отдельная сборка")

    both = builds(g)
    assert both == {"duskfall": ["duskfall", "1.0", "import_only"],
                    "hollow-crown": ["hollow-crown", "r7", "import_only"]}, both
    win.click("Действия: duskfall")
    win.click("Сделать активным")
    time.sleep(1)
    win.click("Мои моды")
    win.see("Основа сборки")
    win.click("Добавить в профиль")
    win.see("Нужна отдельная сборка")
    win.see("Профиль «duskfall» не изменён")
    win.click("Посмотреть конфликты")
    win.see("regulation.bin")
    win.shot("overhaul-conflict")
    win.click("Создать новый профиль")
    win.see("Новая сборка: hollow-crown")
    win.click("Создать сборку", last=True)
    win.see("Действия: hollow-crown 2")
    now = builds(g)
    assert now == {**both, "hollow-crown 2": both["hollow-crown"]}, now
    g.ok("две основы вместе: отказ, прежний профиль цел, новый создан из установленного")

    # Перезапуск: рецепт читается с диска, а не из памяти.
    win.crash()
    win.start()
    win.see("Активный профиль", 40)
    wizard(g, "Выбрать папку мода", source)
    win.see("Состав и требования заданы рецептом")
    assert not win.find("Убрать из сборки", win.BUTTON), "состав точного рецепта можно менять"
    finish(g, "hollow-crown 3")
    assert builds(g)["hollow-crown 3"] == both["hollow-crown"]
    versions = [p for p in g.data.glob("mods/*/*") if p.is_dir()]
    assert len(versions) == 2, versions
    assert len(list(g.data.glob("recipes/*.json"))) == 2
    g.ok("тот же источник после перезапуска: рецепт применён, файлы второй раз не копировались")

    win.click("Играть")
    win.see("Отдельное сохранение не подтверждено")
    win.see("Запустить игру")
    assert not win.find("Запустить игру", win.BUTTON), "запуск с непроверенным сейвом открыт"
    win.shot("overhaul-launch")
    win.keys("Escape")
    win.click("Диагностика")
    win.see("Большой мод и его требования")
    win.see("Проверенного рецепта нет")
    win.shot("overhaul-doctor")
    assert not (g.ctl / "argv").exists(), "ME3 или Steam вызывались"
    names = [p.name for p in (g.data / "mods").rglob("*")]
    assert "launcher.exe" not in names and "update.bat" not in names, names
    assert not [p for p in (g.data / "staging").iterdir() if p.is_dir()], "остался временный снимок"
    assert tree(source) == before, "папка мода изменилась"
    g.ok("запуск закрыт с причиной, программ автора в библиотеке нет, источник не изменён")


def library(g, name):
    """Версии мода из БД: метка → папка."""
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        rows = db.execute("SELECT v.version_label, hex(m.id), hex(v.id) FROM mod_versions v"
                          " JOIN mods m ON m.id = v.mod_id WHERE m.name = ?", (name,)).fetchall()
    return {label: g.data / "mods" / str(uuid.UUID(m)) / str(uuid.UUID(v)) for label, m, v in rows}


def active(g):
    """Версия мода в профиле и число снимков."""
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        [[label]] = db.execute("SELECT v.version_label FROM profile_mods p JOIN mod_versions v ON v.id = p.version_id")
        [[count]] = db.execute("SELECT count(*) FROM profile_snapshots")
    return label, count


def add_version(g, archive, target, version):
    win = g.win
    win.click("Обзор модов")
    win.click("Выбрать архив")
    win.pick(archive)
    win.see("Пересечения с профилем")
    if target:
        win.choose("Что установить")
        win.see(f"Новая версия: {target}")
    win.click("Метка версии", ENTRY)
    win.keys("ctrl+a")
    win.type(version)
    win.click("Установить", last=True)


def scenario_versions(g):
    win = g.win
    g.first_profile()
    add_version(g, g.root / "first.zip", None, "1.0")
    win.see("1 мод")
    add_version(g, g.root / "second.zip", "first", "2.0")
    win.see("Сменить версию: first", 40)
    win.see("Что изменится")
    win.see("Изменятся файлы: 2")
    win.see("Сохранения не меняются")
    assert active(g) == ("1.0", 0), "профиль изменился до подтверждения"
    win.shot("version-plan")
    win.click("Сменить версию", last=True)
    # Уведомления в углу WebKitGTK экранному диктору не отдаёт, итог виден по БД.
    g.until("версия не изменилась", lambda: active(g) == ("2.0", 1))
    g.ok("две версии мода: разница показана, профиль обновлён, снимок сохранён")

    win.click("История")
    win.click("Сравнить и откатить…")
    win.see("Сохранения не откатываются: персонаж")
    win.choose("Что вернуть")
    win.see("Только мод «first»")
    win.see("Что изменится")
    win.shot("rollback-one")
    win.click("Откатить мод", last=True)
    g.until("мод не откатился", lambda: active(g) == ("1.0", 2))
    time.sleep(1)
    # Верхний снимок сделан перед откатом: в нём версия 2.0.
    win.click("Сравнить и откатить…")
    win.click("Откатить сборку", last=True)
    g.until("сборка не откатилась", lambda: active(g) == ("2.0", 3))
    time.sleep(1)
    win.click("Сравнить и откатить…")
    win.click("Откатить сборку", last=True)
    g.until("сборка не откатилась", lambda: active(g) == ("1.0", 4))
    g.ok("откат одного мода и всей сборки, сохранения не тронуты")

    folder = library(g, "first")["1.0"]
    (folder / "package/regulation.bin").write_text("порча")
    (folder / "notes.txt").write_text("мои заметки")
    win.click("Диагностика")
    win.click("Зависимости")
    win.see("Файлы мода изменены или пропали", 40)
    win.shot("doctor-damaged")
    win.click("Проверить и восстановить")
    win.see("Установленные версии")
    win.click("Проверить файлы", last=True)
    win.see("Повреждена")
    win.see("notes.txt")
    win.quiet()
    win.shot("mod-damaged")
    win.click("Восстановить из архива")
    win.pick(g.root / "second.zip")
    win.see("Это не тот источник", 40)
    win.click("Восстановить из архива")
    win.pick(g.root / "first.zip")
    win.see("Файлы целы", 40)
    assert (folder / "package/regulation.bin").read_text() == "a"
    [kept] = (g.data / "staging").glob("damaged-*")
    assert (kept / "notes.txt").read_text() == "мои заметки"
    win.click("Диагностика")
    win.click("Зависимости")
    win.see("Зависимости: всё в порядке", 40)
    g.ok("порча найдена, чужой архив отклонён, версия восстановлена, прежняя папка отложена")

    win.click("Мои моды")
    win.see("Папка до восстановления: first, 1.0")
    win.quiet()
    win.shot("cleanup-kept")
    win.click("Удалить…", last=True)
    win.see("Удалить отложенную копию?")
    assert kept.exists(), "копия удалена без подтверждения"
    win.click("Удалить", last=True)
    g.until("отложенная копия осталась", lambda: not kept.exists())
    g.ok("отложенная копия показана с размером и удалена после подтверждения")

    win.click("Диагностика")
    win.click("Отчёт")
    win.see("schemaVersion")
    win.shot("report")
    win.click("Сохранить как…")
    win.save_as(g.root / "home/report.json")
    saved = g.root / "home/report.json"
    g.until("отчёт не сохранён", lambda: saved.exists() and saved.stat().st_size > 0)
    report = saved.read_text()
    assert json.loads(report)["schemaVersion"] == 1
    assert str(g.root) not in report and "first" not in report and STEAM_ID not in report, report
    g.ok("отчёт показан и сохранён через системный диалог, путей и названий в нём нет")

    win.quiet()
    newer = library(g, "first")["2.0"]
    win.click("Мои моды")
    win.click("first", ("link",))
    win.click("Удалить версию 2.0")
    win.see("Удалить нельзя: версия ещё используется")
    win.see("Снимки в истории")
    win.shot("removal-used")
    win.click("Отмена", last=True)
    assert newer.exists()
    # Удаляем старые снимки вручную: текущий защищён, а после удаления старых версия 2.0 свободна,
    # но её файлы остаются на диске до отдельного удаления человеком.
    win.click("Профили")
    win.click("История")
    win.see("Текущая сборка")
    win.click("Удалить текущий снимок")
    win.see("Нельзя удалить снимок текущей сборки")
    win.click("Отмена", last=True)
    assert active(g) == ("1.0", 4)
    win.click("Удалить снимок ")
    win.see("Новых свободных версий не появится")
    win.click("Удалить снимок", last=True)
    g.until("первый старый снимок не удалён", lambda: active(g) == ("1.0", 3))
    win.click("Удалить снимок ")
    win.see("Освободятся версии модов")
    win.see("2.0")
    win.shot("snapshot-remove")
    win.click("Удалить снимок", last=True)
    g.until("второй старый снимок не удалён", lambda: active(g) == ("1.0", 2))
    win.see("Освободились версии для удаления")
    assert newer.exists(), "файлы версии стёрлись автоматически вместе со снимком"
    g.ok("удаление старых снимков: текущий защищён, освободившаяся версия 2.0 и размер показаны, файлы целы")

    win.quiet()
    (newer / "own.txt").write_text("мой файл")
    (newer / "package/parts").chmod(0o555)
    win.click("Мои моды")
    win.click("first", ("link",))
    win.click("Удалить версию 2.0")
    win.see("own.txt")
    win.see("Вместе с версией сотрутся")
    win.shot("removal-plan")
    assert newer.exists()
    win.click("Удалить версию", last=True)
    win.see("Не стёрлась папка удалённой версии", 40)
    win.see("Permission denied")
    assert not newer.exists() and list(library(g, "first")) == ["1.0"]
    win.quiet()
    win.shot("cleanup-stuck")
    g.ok("удаление по плану: ссылки и посторонний файл показаны, застрявшая папка объяснена")

    add_version(g, g.root / "second.zip", None, "9.0")
    win.see("9.0", 40)
    assert "9.0" in library(g, "second")
    g.ok("застрявшая папка не мешает импорту другого мода")
    [stuck] = (g.data / "staging").glob("import-*_*")
    (stuck / "removed/package/parts").chmod(0o755)
    win.click("Мои моды")
    g.until("уборка не закончена", lambda: not stuck.exists())
    win.gone("Не стёрлась папка")
    win.quiet()
    # Удаляем профиль, чтобы освободить последнюю версию 1.0 и проверить удаление записи мода.
    win.click("Профили")
    win.click("Действия: Мой профиль")
    win.click("Удалить профиль…")
    win.click("Удалить", last=True)
    g.until("профиль не удалён", lambda: not library_profiles(g))
    win.quiet()
    win.click("Мои моды")
    win.click("first", ("link",))
    win.click("Удалить версию 1.0")
    win.click("Удалить версию", last=True)
    g.until("последняя версия осталась", lambda: not folder.exists())
    assert library(g, "first") == {}
    g.ok("после возврата прав уборка закончена, последняя версия удалена вместе с записью мода")


def settings_of(g, name):
    """Действующий файл настроек сборки, её обязательные и ваши значения, число снимков."""
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        [[profile, text]] = db.execute("SELECT hex(id), settings_json FROM profiles WHERE name = ?", (name,))
        [[count]] = db.execute("SELECT count(*) FROM profile_snapshots WHERE hex(profile_id) = ?", (profile,))
    saved = json.loads(text)
    slot = f"runtime-{saved['config_slot']}" if "config_slot" in saved else "runtime-workspace"
    return g.data / "profiles" / str(uuid.UUID(profile)) / slot / "ashen/config/ashen.ini", saved["overrides"], count


def open_settings(g, name):
    win = g.win
    win.click("Профили")
    win.click(name, ("link",))
    win.click("Настройки", ("page tab",))
    win.see("Настройки сборки")


def scenario_import(g):
    win = g.win
    g.first_profile()

    win.click("Обзор модов")
    win.click("Выбрать архив")
    win.pick(g.root / "lantern.7z")
    win.see("7z, ")
    win.see("Пересечения с профилем")
    win.click("Установить", last=True)
    win.see("1 мод")
    [folder] = library(g, "lantern").values()
    assert (folder / "package/parts/am_f_2020.partsbnd.dcx").read_text() == "lantern"
    g.ok("обычный мод установлен из 7z")

    source = g.root / "loose-mod"
    before = tree(source)
    win.click("Обзор модов")
    win.click("Выбрать архив")
    win.pick(g.root / "packed.rar")
    win.see("RAR в Runekeeper не открывается", 40)
    win.shot("rar")
    win.click("Выбрать распакованную папку")
    win.pick(source)
    win.see("Папка, ", 40)
    win.see("Пересечения с профилем")
    win.shot("folder-plan")
    win.click("Установить", last=True)
    win.see("2 мода")
    [folder] = library(g, "loose-mod").values()
    assert (folder / "package/menu/hud.gfx").read_text() == "loose"
    assert tree(source) == before, "выбранная папка изменилась"
    g.ok("RAR отклонён с советом, по нему обычный мод установлен из папки")

    source = g.root / "crowd"
    before = tree(source)
    win.click("Обзор модов")
    win.click("Выбрать папку")
    win.pick(source)
    win.see("Непонятно, чьи: 1 файл", 40)
    win.see("Не нужно для работы: 3 файла")
    win.see("ME3 сам загружает моды")
    win.shot("crowd")
    win.choose("К какому моду отнести MapForGoblins.ini", "Home")
    win.gone("Непонятно, чьи")
    win.shot("crowd-moved")
    win.click("Установить 3 мода")
    win.see("5 модов")
    natives = {}
    for name in ("AdjustTheFov", "er_adaptive_bosses", "er_grace_sandbox"):
        [folder] = library(g, name).values()
        natives[name] = sorted(tree(folder / "natives"))
    assert natives == {
        "AdjustTheFov": ["AdjustTheFov.dll", "AdjustTheFov/config.ini", "MapForGoblins.ini"],
        "er_adaptive_bosses": ["adaptive_bosses.toml", "er_adaptive_bosses.dll"],
        "er_grace_sandbox": ["er_grace_sandbox.dll", "er_grace_sandbox.toml", "grace_maps/surface.rgba"],
    }, natives
    assert not library(g, "lua") and not library(g, "modengine2"), "загрузчик установлен без спроса"
    assert tree(source) == before, "выбранная папка изменилась"
    g.ok("общая папка разделена на три мода, файл перенесён вручную, журналы и загрузчики не взяты")

    win.click("Мои моды")
    win.click("Импортировать большой мод")
    win.click("Рецепт из файла…")
    win.pick(g.root / "danger.json")
    win.see("Рецепт отклонён")
    win.shot("recipe-rejected")
    assert not win.find("Сохранить рецепт", win.BUTTON)
    assert not list(g.data.glob("recipes/*.json")), "опасный рецепт сохранён"
    win.keys("Escape")
    g.ok("опасный рецепт отклонён, на диск ничего не записано")

    win.click("Обзор модов")
    win.click("Выбрать архив мода")
    win.pick(g.root / "ashen.7z")
    win.see("Шаг 1 из 4")
    win.click("Рецепт из файла…")
    win.pick(g.root / "recipe.json")
    win.see("Рецепт написан для выбранного источника")
    win.see("Не проверен")
    win.shot("recipe")
    assert not list(g.data.glob("recipes/*.json")), "предпросмотр сохранил рецепт"
    win.click("Сохранить рецепт")
    win.see("Рецепт задаёт состав и требования")
    assert len(list(g.data.glob("recipes/*.json"))) == 1
    win.click("Далее")
    win.see("Состав и требования заданы рецептом")
    finish(g, "ashen")
    assert builds(g) == {"ashen": ["ashen", "2.1", "import_only"]}, builds(g)
    first, _, _ = settings_of(g, "ashen")
    assert first.read_text() == "[world]\nfog = 3\nlimit = 10\n", first.read_text()
    assert "start.exe" not in [p.name for p in (g.data / "mods").rglob("*")]
    g.ok("большой мод из 7z собран по чужому рецепту, программы автора в библиотеке нет")

    win.click("Настройки", ("page tab",))
    win.see("Настройки сборки")
    win.choose("Значение world.fog", "Up")
    win.see("Правки ещё не сохранены")
    assert not win.find("Значение world.limit", ("combo box", *ENTRY)), "обязательное значение можно менять"
    win.shot("settings-edit")
    win.click("Сохранить настройки")
    g.until("настройка не сохранилась", lambda: settings_of(g, "ashen")[2] == 1)
    now, own, _ = settings_of(g, "ashen")
    changed = "[world]\nfog = 1\nlimit = 10\n"
    assert now != first and now.read_text() == changed, now.read_text()
    assert own == {"ashen/config/ashen.ini": {"world.fog": 1}}, own
    assert first.read_text() == "[world]\nfog = 3\nlimit = 10\n", "файлы снимка изменились"
    g.ok("настройка готовой сборки изменена: новые файлы, снимок, обязательное значение закрыто")

    win.crash()
    win.start()
    win.see("Активный профиль", 40)
    open_settings(g, "ashen")
    win.see("Вернуть значение автора: world.fog")
    assert settings_of(g, "ashen")[0] == now and now.read_text() == changed
    g.ok("настройка пережила перезапуск")

    now.write_text("[world]\nfog = 77\n")
    win.click("Главная")
    open_settings(g, "ashen")
    win.see("Файлы настроек изменены или удалены не в Runekeeper")
    win.find("Собрать файлы заново", win.BUTTON).scroll_to(win.atspi.ScrollType.ANYWHERE)
    time.sleep(0.5)
    win.shot("settings-drift")
    win.click("Собрать файлы заново")
    g.until("файлы не собраны", lambda: settings_of(g, "ashen")[2] == 2)
    g.until("правка не отложена", lambda: list(g.data.glob("profiles/*/changed-config-*")))
    [kept] = g.data.glob("profiles/*/changed-config-*")
    assert (kept / "ashen/config/ashen.ini").read_text() == "[world]\nfog = 77\n"
    assert settings_of(g, "ashen")[0].read_text() == changed
    win.click("Мои моды")
    win.see("Изменённые настройки профиля: ashen")
    g.ok("ручная правка не потеряна: файлы собраны заново, прежние видны в «Уборке»")

    win.click("Профили")
    win.click("ashen", ("link",))
    win.click("История", ("page tab",))
    # Нижний снимок сделан до первой правки.
    win.click("Сравнить и откатить…", last=True)
    win.see("Изменятся настройки сборки")
    win.click("Откатить сборку", last=True)
    g.until("сборка не откатилась", lambda: settings_of(g, "ashen")[0] == first)
    assert first.read_text() == "[world]\nfog = 3\nlimit = 10\n" and settings_of(g, "ashen")[1] == {}
    assert not [p for p in (g.data / "staging").iterdir() if p.is_dir()], "остался временный снимок"
    assert not (g.ctl / "argv").exists(), "ME3 или Steam вызывались"
    g.ok("откат к снимку вернул прежние настройки вместе с файлами")


def main_state(g):
    """Основной профиль целиком: запись, моды и снимки. Копия безопасного режима сюда не входит."""
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        [row] = db.execute("SELECT * FROM profiles WHERE name = 'Мой профиль'").fetchall()
        mods = db.execute("SELECT * FROM profile_mods WHERE profile_id = ? ORDER BY 1, 2", (row[0],)).fetchall()
        [[snapshots]] = db.execute("SELECT count(*) FROM profile_snapshots WHERE profile_id = ?", (row[0],))
    return hashlib.sha256(repr((row, mods)).encode()).hexdigest(), snapshots


def enabled(g):
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        return {name for [name] in db.execute(
            "SELECT m.name FROM profile_mods x JOIN mod_versions v ON v.id = x.version_id JOIN mods m ON m.id = v.mod_id"
            " JOIN profiles p ON p.id = x.profile_id WHERE x.enabled = 1 AND p.name = 'Мой профиль'")}


def runs(g):
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        return [json.loads(x) for [x] in db.execute("SELECT state_json FROM safe_mode_runs")]


CHECKING = "Закройте игру и оцените, как она работала"


def launch_step(g, first=False):
    win = g.win
    (g.ctl / "stop").unlink(missing_ok=True)
    (g.ctl / "result").unlink(missing_ok=True)
    assert not win.find("Сломано", win.BUTTON), "шаг можно оценить до запуска"
    win.click("Запустить проверку…")
    win.see("Запускается копия профиля")
    if first:
        win.choose("Аккаунт с сохранениями")
        win.see("будет создана копия сохранения основного профиля")
        win.check("Разрешаю копирование")
    win.see("Команда запуска")
    win.check("Я прочитал предупреждения")
    if first:
        win.shot("safe-launch")
    win.click("Запустить игру")
    win.see(CHECKING, 30)


def close_game(g):
    g.stop()
    g.win.gone(CHECKING)
    return "Сломано" if (g.ctl / "result").read_text().strip() == "1" else "Работает"


def scenario_safemode(g):
    win = g.win
    g.first_profile()
    g.install_engine()
    for path, folder in (("first.zip", False), ("lantern.7z", False), ("loose-mod", True)):
        win.click("Обзор модов")
        win.click("Выбрать папку" if folder else "Выбрать архив")
        win.pick(g.root / path)
        win.see("Пересечения с профилем", 40)
        win.click("Установить", last=True)
        win.see("Действия: Мой профиль", 40)
    g.until("моды не добавлены", lambda: enabled(g) == {"first", "lantern", "loose-mod"})

    def link(version=None):
        win.click("Мои моды")
        win.click("loose-mod", ("link",))
        win.click("Указать связь")
        win.click("С каким модом", ("combo box",))
        win.keys("Down", "Down", "Return")
        if version:
            win.click("Подходящие версии", ENTRY)
            win.type(version)
        win.quiet()
        win.click("Сохранить связь")
        win.see("указали вы")

    link()
    win.see("lantern")
    win.shot("dependency")
    win.click("Профили")
    win.see("Нарушенных связей не найдено")
    win.check("Включить мод «lantern»")
    win.see("Без этого мода перестанут работать")
    win.shot("impact")
    win.click("Отмена", last=True)
    assert "lantern" in enabled(g), "мод выключен без подтверждения"
    win.check("Включить мод «lantern»")
    win.click("Всё равно выключить")
    g.until("мод не выключен", lambda: enabled(g) == {"first", "loose-mod"})
    win.see("Включить «lantern»")
    win.quiet()
    win.shot("dependency-plan")
    assert enabled(g) == {"first", "loose-mod"}, "шаг плана выполнился сам"
    win.click("Включить", ("button", "push button"))
    g.until("шаг плана не выполнен", lambda: "lantern" in enabled(g))
    g.ok("зависимость указана, зависящий мод назван до выключения, шаг плана вернул мод по кнопке")

    link(">=1")
    win.click("Диагностика")
    win.click("Зависимости", win.BUTTON)
    win.see("Неизвестно, подходит ли: lantern")
    win.see("Это не значит, что моды совместимы")
    win.shot("dependency-unknown")
    g.ok("версию-дату с диапазоном сравнить нельзя: показано «неизвестно», а не «совместимо»")

    g.play(copy=True)
    g.running()
    g.stop()
    g.finished()
    main = g.own()
    before = (main_state(g), hashlib.sha256(main.read_bytes()).hexdigest())
    [culprit] = library(g, "lantern").values()
    (g.ctl / "culprit").write_text(str(culprit))

    win.quiet()
    win.click("Диагностика")
    win.click("Безопасный режим")
    win.see("Основной профиль и его сохранение не меняются")
    win.shot("safe-start")
    assert not runs(g), "проверка началась без подтверждения"
    win.click("Начать проверку")
    win.see("Включены все моды")
    win.see("Запустите этот шаг и закройте игру")
    win.shot("safe-step")
    assert (g.ctl / "argv").read_text().count(main.name) == 0

    launch_step(g, first=True)
    assert not win.find("Отменить проверку", win.BUTTON), "проверку можно отменить во время игры"
    win.see("Идёт проверочный запуск")
    win.shot("safe-running")
    verdict = close_game(g)
    assert verdict == "Сломано", verdict
    win.quiet()
    win.click(verdict)
    win.see("Шаг 2")
    win.see("Моды выключены")
    g.ok("безопасный режим: копия запущена с согласием, во время игры действия закрыты, сбой повторился")

    # Первый перезапуск — после игры, до оценки. Второй — посреди игры.
    launch_step(g)
    verdict = close_game(g)
    assert verdict == "Работает", verdict
    win.crash()
    win.start()
    win.see("Безопасный режим не закончен", 40)
    win.shot("safe-restart")
    win.click("Продолжить проверку")
    win.see("Шаг 2")
    assert len(runs(g)[0]["trials"]) == 1
    win.click(verdict)
    win.see("Шаг 3")
    launch_step(g)
    win.crash()
    win.start()
    win.see(CHECKING, 40)
    win.click("Диагностика")
    verdict = close_game(g)
    win.click("Продолжить проверку")
    win.see("Шаг 3")
    win.click(verdict)
    win.see("Шаг 4")
    g.ok("приложение убито до оценки и посреди игры: поиск продолжен с того же шага")

    win.click("Мои моды")
    win.click("lantern", ("link",))
    win.see("Мод участвует в безопасном режиме")
    win.click("Удалить версию")
    win.see("Удалить нельзя: версия ещё используется")
    win.see("Проверка: Мой профиль")
    win.shot("safe-library")
    win.keys("Escape")
    win.click("Диагностика")
    win.click("Продолжить проверку")
    for number in range(4, 12):
        if "Вероятная причина" in win.text():
            break
        launch_step(g)
        verdict = close_game(g)
        win.quiet()
        win.click(verdict)
        g.until("ответ не записан", lambda: len(runs(g)[0]["trials"]) == number)
        time.sleep(1)
    win.see("Вероятная причина: lantern")
    win.quiet()
    win.shot("safe-found")
    g.ok(f"причина найдена верно за {len(runs(g)[0]['trials'])} запусков")

    [copy] = [p for p in g.saves.glob("rk-*.sl2") if p != main]
    assert (main_state(g), hashlib.sha256(main.read_bytes()).hexdigest()) == before, "основной профиль изменился"
    win.click("Завершить проверку")
    win.see("Завершить проверку?")
    assert copy.exists(), "сейв удалён без подтверждения"
    win.click("Завершить проверку", last=True)
    g.until("проверка не закрыта", lambda: not runs(g))
    win.see("Проверки сборки", 40)
    assert not copy.exists() and library_profiles(g) == [("Мой профиль",)], library_profiles(g)
    after = (main_state(g), hashlib.sha256(main.read_bytes()).hexdigest())
    assert after == before, (before, after)
    print(f"основной профиль {after[0][0][:16]}, сейв {after[1][:16]}: до и после одинаковы")
    g.ok("завершение: копия и тестовый сейв убраны, основной профиль и сейв совпали по SHA-256")


class Agent:
    """Клиент MCP: тот же бинарник без дисплея, протокол построчно."""

    def __init__(self):
        env = {k: v for k, v in os.environ.items() if k != "DISPLAY"}
        self.process = subprocess.Popen(["/app/runekeeper", "mcp"], env=env, text=True,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.number = 0
        start = {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "gate", "version": "1"}}
        self.request("initialize", start)
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def request(self, method, params):
        self.number += 1
        self.send({"jsonrpc": "2.0", "id": self.number, "method": method, "params": params})
        answer = json.loads(self.process.stdout.readline())
        assert answer["id"] == self.number, answer
        return answer["result"]

    def call(self, tool, /, code=None, **arguments):
        result = self.request("tools/call", {"name": tool, "arguments": arguments})
        value = result["structuredContent"]
        assert value.get("code") == code and result["isError"] == bool(code), value
        return value

    def close(self):
        self.process.stdin.close()
        assert self.process.wait(20) == 0


def scenario_mcp(g):
    win = g.win
    g.first_profile()
    g.install_engine()
    agent = Agent()
    agent.call("overview", code="AGENT_ACCESS_OFF")
    win.click("Настройки")
    win.check("Разрешить доступ")
    win.see("claude mcp add --scope user runekeeper -- '/app/runekeeper' mcp")
    seen = agent.call("overview")
    assert seen["access"] == {"level": "read", "agent_may_consent": False}, seen
    new = {"name": "От агента", "installation_id": seen["installations"][0]["id"], "runtime_id": seen["installations"][0]["runtimes"][0]["id"]}
    agent.call("create_profile", code="AGENT_LEVEL_LOW", **new)
    win.click("Что разрешено", ("combo box",))
    win.keys("Down", "Down", "Return")
    win.see("Агент может ещё и запускать игру")
    win.shot("agent-settings")
    g.ok("доступ закрыт по умолчанию, выключатель и уровень из окна действуют сразу")

    win.click("Профили")
    made = agent.call("create_profile", **new)["profile_id"]
    win.see("Действия: От агента")
    active = seen["active_profile_id"]
    found = agent.call("preview_import", path=str(g.root / "first.zip"), profile_id=active)
    agent.call("import_mod", import_id=found["import_id"], name="Мод агента", version="1.0", profile_id=active)
    win.click("Мои моды")
    win.see("Мод агента")
    g.ok("открытое окно показало профиль и мод агента без перезапуска")

    doomed = agent.call("plan_action", action={"kind": "delete_profile", "profile_id": made})
    g.profile("Из окна")
    agent.call("execute_plan", code="PLAN_EXPIRED", plan_id=doomed["plan_id"])
    assert ("От агента",) in library_profiles(g)
    g.ok("изменение в окне отменило план удаления")

    account = agent.call("list_saves", profile_id=active)["accounts"]["accounts"][0]["id"]
    launch = {"kind": "launch", "profile_id": active, "account_id": account}
    plan = agent.call("plan_action", action=launch)
    agent.call("execute_plan", code="CONSENT_REQUIRED", plan_id=plan["plan_id"])
    win.see("ИИ-агент просит согласия")
    win.see("Обычное сохранение будет скопировано")
    win.shot("agent-request")
    assert not list(g.saves.glob("rk-*.sl2"))
    win.click("Разрешить", ("button", "push button"))
    win.gone("ИИ-агент просит согласия")
    agent.call("execute_plan", plan_id=plan["plan_id"])
    win.click("Профили")
    g.running()
    # Клиент отключился, а сервер доводит сессию до конца.
    agent.process.stdin.close()
    time.sleep(2)
    assert agent.process.poll() is None, "сервер бросил идущую игру"
    g.stop()
    g.finished()
    assert agent.process.wait(20) == 0
    assert g.own().read_text() == "PROGRESS"
    g.ok("запуск после согласия в окне: окно видело сессию, сервер дождался выхода из игры")

    win.click("Настройки")
    # Роль заголовка <details> у WebKitGTK своя, поэтому она берётся из дерева.
    roles = {win.describe(node)[0] for node in win.nodes() if "Последние действия агента" in win.describe(node)[1:]}
    win.click("Последние действия агента", roles)
    win.see("CONSENT_REQUIRED")
    win.shot("agent-log")
    g.ok("журнал действий агента показан")


# Окно с PID игры, как его создаёт Wine. Стоит за краем экрана, чтобы не закрывать окно Runekeeper.
GAME_WINDOW = """import ctypes, pathlib, sys, time
pid, ctl = int(sys.argv[1]), pathlib.Path(sys.argv[2])
x = ctypes.CDLL("libX11.so.6")
x.XOpenDisplay.restype = ctypes.c_void_p
display = ctypes.c_void_p(x.XOpenDisplay(None))
x.XDefaultRootWindow.restype = x.XCreateSimpleWindow.restype = x.XInternAtom.restype = ctypes.c_ulong
root = ctypes.c_ulong(x.XDefaultRootWindow(display))
window = ctypes.c_ulong(x.XCreateSimpleWindow(display, root, 2000, 0, 640, 400, 0, 0, 0))
atom = ctypes.c_ulong(x.XInternAtom(display, b"_NET_WM_PID", 0))
x.XChangeProperty(display, window, atom, ctypes.c_ulong(6), 32, 0, ctypes.byref(ctypes.c_ulong(pid)), 1)
x.XMapWindow(display, window)
x.XFlush(display)
while not (ctl / "window-closed").exists():
    if (ctl / "window-hidden").exists():
        x.XUnmapWindow(display, window)
        x.XFlush(display)
    time.sleep(0.1)
"""
HUNG = "Игра зависла при выходе"


def with_window(g):
    """Игра с окном, которая не реагирует на мягкое закрытие."""
    (g.ctl / "window.py").write_text(GAME_WINDOW)
    script = g.ctl / "game.sh"
    # Копия процесса между fork и exec недолго видна под именем игры. Наблюдение она сбивать не должна.
    loop = "sleep 0.05; done"
    text = script.read_text()
    assert text.count(loop) == 1
    text = text.replace(loop, "sleep 0.05; [ $((i % 20)) = 0 ] && (sleep 0.3; :); done")
    script.write_text("trap '' TERM\n" + 'python3 -I "$1/window.py" $$ "$1" &\n' + text)


def states(g):
    last = max((g.data / "logs").glob("session-*.jsonl"), key=lambda p: p.stat().st_mtime)
    rows = [json.loads(x) for x in last.read_text().splitlines()]
    return [(x["time"], x["session"]) for x in rows if x["event"] == "state"]


def last_state(g):
    return states(g)[-1][1]


def closed(g, code):
    """Обычная очистка прошла, итог — закрытие из лаунчера, а не сбой."""
    try:
        g.until("сессия не завершилась", lambda: last_state(g)["status"] in ("completed", "failed"), 60)
    except AssertionError:
        print([(at, s["status"], s["errorCode"], s["closing"]) for at, s in states(g)], int(time.time()))
        raise
    end = last_state(g)
    assert (end["status"], end["errorCode"], end["exitCode"]) == ("completed", "CLOSED_BY_LAUNCHER", code), end
    assert end["backupAfter"], end
    g.win.gone("Закрываем игру")
    assert "Последний запуск" not in g.win.text()


def scenario_close(g):
    win = g.win
    g.first_profile()
    g.install_engine()
    g.play(copy=True)
    g.running()
    win.click("Закрыть игру")
    win.see("Несохранённый прогресс пропадёт")
    win.shot("close-confirm")
    assert last_state(g)["status"] == "running"
    win.click("Закрыть игру", last=True)
    closed(g, 143)
    g.ok("кнопка: подтверждение, мягкое закрытие, копия сейва, итог «закрыта из лаунчера»")

    with_window(g)
    g.play()
    g.running()
    win.crash()
    win.start()
    g.running()
    began = time.time()
    win.click("Закрыть игру")
    win.click("Закрыть игру", last=True)
    win.see("Закрываем игру")
    closed(g, None)
    assert time.time() - began >= 10
    g.ok("после перезапуска лаунчера зависшая игра закрыта принудительно через 10 с")

    (g.ctl / "window-closed").unlink(missing_ok=True)
    g.play()
    g.running()
    time.sleep(3)
    (g.ctl / "window-closed").touch()
    began = time.time()
    win.see(HUNG, 45)
    noticed = time.time()
    assert noticed - began >= 29, noticed - began
    win.see("Runekeeper закроет её через")
    win.shot("hung")
    closed(g, 137)
    # Отсчёт 30 с и ещё 10 с после мягкого сигнала.
    assert time.time() - noticed >= 38, time.time() - noticed
    g.ok("окно исчезло: через 30 с предупреждение, после отсчёта игра закрыта")


def scenario_hang(g):
    win = g.win
    g.first_profile()
    g.install_engine()
    with_window(g)
    g.play(copy=True)
    g.running()
    time.sleep(3)
    (g.ctl / "window-hidden").touch()
    time.sleep(36)
    assert HUNG not in win.text() and last_state(g)["closing"] is None, last_state(g)
    g.ok("скрытое окно 36 с: зависанием не считается")
    (g.ctl / "window-closed").touch()
    # Окно было видимым раньше, поэтому его исчезновение считается.
    win.see(HUNG, 45)
    win.click("Не закрывать")
    win.gone(HUNG)
    g.running()
    time.sleep(42)
    now = last_state(g)
    assert (now["status"], now["closing"]["state"]) == ("running", "kept"), now
    assert HUNG not in win.text()
    g.ok("«Не закрывать»: игра работает и после срока отсчёта")
    g.stop()
    g.finished()
    assert last_state(g)["errorCode"] is None, last_state(g)
    g.ok("игра закрылась сама, итог обычный")


def library_profiles(g):
    with sqlite3.connect(f"file:{g.data / 'db/launcher.sqlite'}?mode=ro", uri=True) as db:
        return db.execute("SELECT name FROM profiles").fetchall()


def inside(root, scenario):
    log = open(root / "xvfb.log", "wb")
    screen = subprocess.Popen(["Xvfb", ":7", "-screen", "0", "1280x800x24", "-nolisten", "tcp",
                               "-extension", "GLX"], stderr=log)
    for _ in range(50):
        # Файл сокета появляется раньше, чем сервер начинает отвечать.
        if subprocess.run(["xdotool", "getdisplaygeometry"], capture_output=True).returncode == 0:
            break
        time.sleep(0.1)
    else:
        sys.exit((root / "xvfb.log").read_text())
    g = Gate(root)
    try:
        g.isolation()
        {"gate": scenario_gate, "failures": scenario_failures, "outside": scenario_outside, "proton": scenario_proton,
         "overhaul": scenario_overhaul, "versions": scenario_versions,
         "import": scenario_import, "safemode": scenario_safemode, "proxy": scenario_proxy,
         "ownproxy": scenario_ownproxy, "mcp": scenario_mcp,
         "close": scenario_close, "hang": scenario_hang}[scenario](g)
        g.private()
        g.originals()
        print(f"{scenario}: пройдено", flush=True)
    except BaseException:
        g.win.shot("error")
        print((root / "app.log").read_text(errors="replace")[-2000:], file=sys.stderr)
        raise
    finally:
        g.stop()
        if g.win.app:
            g.win.app.kill()
        screen.kill()


if __name__ == "__main__":
    if sys.argv[1:2] == ["--inside"]:
        inside(Path(sys.argv[2]), sys.argv[3])
    else:
        parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
        parser.add_argument("scenario", nargs="?", default="gate", 
                            choices=["gate", "failures", "outside", "proton", "overhaul", "versions", "import", "safemode", "proxy", "ownproxy", "mcp", "close", "hang"])
        parser.add_argument("--me3", type=Path, required=True)
        parser.add_argument("--shots", type=Path)
        parser.add_argument("--appimage", type=Path, help="гонять сценарий на настоящем AppImage вместо target/release")
        sys.exit(host(parser.parse_args()))
