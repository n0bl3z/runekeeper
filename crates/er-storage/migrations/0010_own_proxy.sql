-- DLL, которые человек добавил сам. Файлы лежат в library/proxies/<id>/<revision>.
CREATE TABLE own_proxies (
    id BLOB PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    target TEXT NOT NULL,
    load_order TEXT CHECK (load_order IN ('n,b', 'b,n', 'n')),
    revision BLOB NOT NULL,
    files TEXT NOT NULL CHECK (json_valid(files)),
    created_at INTEGER NOT NULL
);

-- Строка есть только у включённых. Копия профиля и снимок её не наследуют.
CREATE TABLE profile_proxies (
    profile_id BLOB NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    proxy_id BLOB NOT NULL REFERENCES own_proxies(id) ON DELETE CASCADE,
    PRIMARY KEY (profile_id, proxy_id)
);

-- Согласие запускать профиль с чужими DLL в папке игры: хеш их имён и содержимого.
CREATE TABLE accepted_dlls (
    profile_id BLOB PRIMARY KEY NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    fingerprint TEXT NOT NULL
);
