# AGENTS.md — контекст для будущих сессий

> Читать перед любой работой в этом репозитории.
> Проект: переписывание Mod Organizer 2 на Rust с целью снизить память.
> Язык общения и документации: **русский**.

---

## Что это за проект

`mo2-rust` — чистый Rust-проект, который должен заменить Mod Organizer 2:

- читать и писать существующие форматы MO2 без миграции;
- строить тот же виртуальный `Data`, что и MO2;
- запускать игру через VFS;
- потреблять меньше памяти.

Уже есть workspace `crates/mo2-formats`, `crates/mo2-core`, `crates/mo2-cli`, `crates/mo2-gui`. Phase 1 (форматы, приоритеты, порядок плагинов) работает на реальном инстансе. Phase 1.4: есть overlay-дерево и анализ конфликтов; `mo2-gui` показывает их в read-only вкладке с фоновым сканированием. VFS ещё не начат.

---

## Обязательное чтение

1. [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — как устроен MO2, какие классы, алгоритмы, форматы, риски.
2. [`docs/TASKS.md`](docs/TASKS.md) — текущая фаза и чеклист.
3. [`docs/DECISIONS.md`](docs/DECISIONS.md) — принятые и открытые решения.
4. [`docs/BASELINE.md`](docs/BASELINE.md) — как мерить память.

Перед началом работы определить, какая фаза активна, и не прыгать через фазы.

---

## Референсная среда

- Установленный MO2: `E:\MO2` (portable), версия **2.5.2**, USVFS **0.5.6.1**.
- Игра: Skyrim Special Edition.
- Профиль `Default` на момент замера: **1746 каталогов в `mods/`**, **1745 строк в `modlist.txt`**, **1602 включено**, **8 foreign**, **1314 строк в `plugins.txt`** (**1313 активных**), **1324 в `loadorder.txt`**, **334 архива**.
- Эти числа **плавающие**: сборка меняется. CLI и скрипты всегда читают их из инстанса, не хардкодить.
- Исходники MO2 (shallow clone) лежат в `C:\Users\LinkenZ\AppData\Local\Temp\opencode\`:
  - `mo2-src` — основное приложение;
  - `mo2-uibase` — интерфейсы плагинов;
  - `usvfs` — VFS;
  - `mo2-game-skyrimse`, `mo2-game-gamebryo` — игровые плагины;
  - `mo2-plugin-python` — Python-прокси.

> Временная папка может быть очищена. Если исходников нет — клонировать заново с GitHub (`ModOrganizer2/*`).

---

## Железные правила

1. **Не писать в `E:\MO2` без явного разрешения.** Это живой инстанс пользователя. Для тестов — копия профиля.
2. **`modlist.txt` хранится в обратном порядке относительно UI.** Первая строка — самый высокий приоритет. При чтении инвертировать, при записи — снова инвертировать.
3. **`plugins.txt` не содержит официальных мастеров** (`Skyrim.esm`, `Update.esm`, DLC, Creation Club). Они загружаются неявно.
4. **Приоритет мода ≠ порядок плагина.** Это две независимые оси.
5. **`meta.ini` и `ModOrganizer.ini` — QSettings INI**, а не обычный INI. Там `@ByteArray(...)`, `@Variant(...)`, escaping.
6. **Запись файлов — атомарная**: temp + rename.
7. **Не обещать цифры по памяти без замеров.** Сначала baseline, потом оптимизация.
8. **USVFS виден только дочерним процессам.** Не ожидать, что проводник увидит моды.

---

## Архитектурные ориентиры

- Ядро не знает про конкретную игру: игровая специфика — в `GameFeature`-аналогах.
- Дерево файлов: узлы + `FileEntry` с основным origin и альтернативами, сортировка по приоритету.
- Конфликты выводятся из origin'ов, а не хранятся отдельно.
- Маппинги VFS генерируются из дерева, `overwrite` — последним.
- Память: `u32`-id, интернирование строк, `SmallVec`, арены, `mimalloc`.

---

## Полезные команды

```powershell
# CLI: сводка, моды, плагины, round-trip
cargo run -p mo2-cli -- inspect --instance E:\MO2
cargo run -p mo2-cli -- mods --instance E:\MO2 --order ui --limit 20
cargo run -p mo2-cli -- plugins --instance E:\MO2 --limit 20
cargo run -p mo2-cli -- roundtrip --instance E:\MO2

# минимальное окно (read-only): моды, плагины, статистика
cargo run -p mo2-gui

# Неблокирующий анализ конфликтов через CLI (может занять время)
cargo run -p mo2-cli -- conflicts --instance E:\MO2 --limit 50
# Только конфликты между модами, без сканирования игровых Data:
cargo run -p mo2-cli -- conflicts --instance E:\MO2 --no-data --json --quiet


# тесты и clippy
cargo test --workspace
cargo clippy --workspace --all-targets

# фикстуры профиля (только чтение инстанса)
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\collect-fixtures.ps1

# посмотреть версию MO2
Select-String -Path E:\MO2\ModOrganizer.ini -Pattern '^version='

# первые/последние строки modlist.txt
Get-Content E:\MO2\profiles\Default\modlist.txt -TotalCount 5
Get-Content E:\MO2\profiles\Default\modlist.txt | Select-Object -Last 5

# количество включённых модов
(Get-Content E:\MO2\profiles\Default\modlist.txt | Where-Object { $_ -match '^\+' }).Count

# количество плагинов
(Get-Content E:\MO2\profiles\Default\plugins.txt | Where-Object { $_ -notmatch '^#' }).Count
```

---

## Чего не делать

- Не переписывать USVFS с нуля на раннем этапе.
- Не тащить Qt/WebEngine в UI, если цель — память.
- Не копировать код MO2 без учёта GPLv3.
- Не строить весь UI до того, как ядро совпало с MO2 на реальном профиле.
- Не оптимизировать «на глаз» — только по профилю и замерам.
