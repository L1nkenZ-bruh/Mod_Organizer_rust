# MO2 → Rust: архитектурный референс и план переписывания

> **Статус:** рабочий черновик для следующего этапа.
> **Референс:** Mod Organizer 2 **2.5.2**, USVFS **0.5.6.1**.
> **Тестовый инстанс:** `E:\MO2`, Skyrim Special Edition, **1746 модов**, **1602 включено**, **1313 плагинов**, **~379 ГБ** файлов модов.
> **Дата:** 2026-11-30.

---

## TL;DR

- MO2 — это Qt6/C++ приложение с VFS (USVFS), профилями и плагинной архитектурой.
- Основные данные: `mods/`, `profiles/`, `downloads/`, `overwrite/`; форматы `modlist.txt`, `plugins.txt`, `meta.ini`, `ModOrganizer.ini`.
- Главная логика: `OrganizerCore` → `DirectoryRefresher` → дерево файлов с origin/priority → VFS-маппинги → USVFS.
- Главные ловушки: `modlist.txt` в обратном порядке; `plugins.txt` без официальных мастеров; приоритет мода ≠ порядок плагина; USVFS видит только дочерние процессы.
- Для Rust: сначала headless-ядро и совместимость форматов, затем VFS через C API USVFS, затем UI. Память экономить на аренах, интернировании строк и `u32`-идентификаторах, а не на микрооптимизациях.
- Самый большой риск — не VFS, а экосистема плагинов и UI-паритет.

---

## 1. Цель и критерии успеха

### Цель

Переписать Mod Organizer 2 на Rust так, чтобы:

1. Сохранить функциональность ядра: установка модов, включение/приоритеты, профили, конфликты, VFS, запуск игры и инструментов.
2. Читать и писать существующие форматы MO2 без конвертации.
3. Существенно снизить потребление памяти по сравнению с Qt6/C++ оригиналом.
4. Остаться на Windows в первую очередь; кросс-платформенность — отдельное решение.

### Критерии успеха

- Для одного и того же профиля Rust-ядро строит **тот же виртуальный `Data`**, что и MO2.
- `modlist.txt`, `plugins.txt`, `loadorder.txt`, `meta.ini`, `ModOrganizer.ini` читаются и пишутся совместимо.
- Игра запускается через VFS и видит моды; реальная папка `Data` не изменяется.
- Потребление памяти ниже baseline MO2 на измеримых сценариях (idle, refresh, 2k модов).
- Существующий профиль можно открыть без миграции.

### Не цели первого этапа

- Бинарная совместимость с существующими C++/Qt-плагинами.
- 100% паритет UI в первый день.
- Все игры MO2 сразу.
- Кроссплатформенность.
- Замена USVFS с первого дня.

---

## 2. Что такое MO2

MO2 — менеджер модов, который не копирует файлы модов в игру, а собирает виртуальную файловую систему для процессов, запущенных через него. Моды лежат в отдельных папках, а USVFS подменяет пути при файловых операциях. Это даёт:

- чистое `Data` игры;
- мгновенное включение/выключение модов;
- профили с разными наборами модов, плагинов, INI и сохранений;
- разрешение конфликтов на уровне отдельных файлов по приоритету.

MO2 также управляет установкой архивов, загрузками с Nexus, порядком плагинов, BSA/BA2, сохранениями и запуском инструментов (LOOT, xEdit, SKSE и т.д.).

---

## 3. Архитектура оригинала

### 3.1 Репозитории и бинарники

MO2 собран из нескольких репозиториев:

| Репозиторий | Назначение |
|---|---|
| `modorganizer` | основное приложение, UI, `OrganizerCore` |
| `modorganizer-uibase` | публичные интерфейсы плагинов |
| `usvfs` | User-Space Virtual File System |
| `modorganizer-game_*` | игровые плагины (Skyrim SE, Fallout 4, Starfield и т.д.) |
| `modorganizer-game_gamebryo` | общая база для Gamebryo/Creation игр |
| `modorganizer-installer_*` | FOMOD, BAIN, wizard, manual, quick, bundle, OMOD |
| `modorganizer-archive` | работа с архивами |
| `modorganizer-bsatk`, `modorganizer-libbsarch` | BSA/BA2 |
| `modorganizer-esptk` | разбор ESP/ESM/ESL |
| `modorganizer-lootcli` | интеграция LOOT |
| `modorganizer-plugin_python` | Python-плагины через pybind11 |
| `modorganizer-nxmhandler` | обработчик `nxm://` |
| `modorganizer-helper` | операции с правами администратора |

В установленном виде:

| Файл | Роль |
|---|---|
| `ModOrganizer.exe` | Qt-приложение |
| `uibase.dll` | интерфейсы плагинов |
| `usvfs_x64.dll`, `usvfs_x86.dll` | VFS-хуки |
| `usvfs_proxy_x86.exe`, `usvfs_proxy_x64.exe` | прокси для 32/64-битных процессов |
| `plugins/*.dll` | game-, installer-, preview-, tool-плагины |
| `plugin_python.dll` | прокси Python-плагинов |
| `nxmhandler.exe` | регистрация и обработка `nxm://` |
| `helper.exe` | админ-операции |

### 3.2 Слои

```text
MainWindow / вкладки / диалоги
            │
OrganizerCore (реализует IOrganizer)
  ├─ ModList / ModInfo*          — левая панель, приоритеты, конфликты
  ├─ PluginList                  — ESP/ESM/ESL, мастера, load order
  ├─ Profile                     — modlist.txt, plugins.txt, INI, saves
  ├─ InstallationManager         — установка архивов, FOMOD/BAIN/...
  ├─ DownloadManager             — NXM, Nexus, downloads
  ├─ DirectoryRefresher          — дерево файлов и конфликтов
  └─ UsvfsConnector ─► usvfs ─► игра/инструменты
            │
OrganizerProxy ─► C++/Python plugins
```

Ключевая идея: **ядро не знает про конкретную игру**. Игровая специфика вынесена в `IPluginGame` и `GameFeature`:

- `GamePlugins` — plugins.txt/loadorder, ESL;
- `DataArchives` — BSA/BA2 и INI;
- `ScriptExtender` — SKSE/F4SE;
- `ModDataChecker` — что считается валидным модом;
- `ModDataContent` — категории содержимого (текстуры, меши, скрипты);
- `LocalSavegames` — локальные сохранения;
- `BSAInvalidation` — archive invalidation;
- `UnmanagedMods` — DLC/CC/файлы вне MO2;
- `SaveGameInfo` — разбор сохранений.

### 3.3 Ключевые классы

| Класс | Файл | LOC* | Роль |
|---|---|---:|---|
| `OrganizerCore` | `src/organizercore.cpp` | 1877 | центральный объект, реализует `IOrganizer` |
| `MainWindow` | `src/mainwindow.cpp` | 3433 | главное окно, вкладки, меню |
| `ModList` | `src/modlist.cpp` | 1329 | модель левой панели |
| `PluginList` | `src/pluginlist.cpp` | 1890 | модель правой панели, load order |
| `Profile` | `src/profile.cpp` | 1094 | профиль, приоритеты, файлы |
| `DirectoryRefresher` | `src/directoryrefresher.cpp` | 409 | построение дерева файлов |
| `InstallationManager` | `src/installationmanager.cpp` | 829 | установка модов |
| `DownloadManager` | `src/downloadmanager.cpp` | 2243 | загрузки |
| `PluginContainer` | `src/plugincontainer.cpp` | 1078 | загрузка/инициализация плагинов |
| `Settings` | `src/settings.cpp` | 2128 | настройки инстанса |
| `OrganizerProxy` | `src/organizerproxy.cpp` | 431 | фасад `IOrganizer` для плагинов |
| `UsvfsConnector` | `src/usvfsconnector.cpp` | 280 | связь с USVFS |
| `ProcessRunner` | `src/processrunner.cpp` | 807 | запуск и ожидание процессов |
| `InstanceManager` | `src/instancemanager.cpp` | 748 | portable/global инстансы |

\* приблизительно, по текущей ветке 2.5.2.

### 3.4 Потоки

- UI — главный поток Qt.
- `DirectoryRefresher` — пул потоков (по умолчанию 10) для обхода модов.
- `DownloadManager` — сетевые операции Qt.
- USVFS — хуки внутри каждого запущенного процесса.
- Обновление дерева идёт асинхронно; запуск ждёт `directoryStructureReady`.

---

## 4. Жизненный цикл

### 4.1 Старт

`src/main.cpp`:

1. Разбор командной строки (`cl::CommandLine`).
2. Проверка единственного экземпляра (`MOMultiProcess`).
3. Выбор инстанса (`InstanceManager`).
4. `MOApplication::firstTimeSetup()`.
5. Цикл `for(;;)`:
   - `app.setup()` — загрузка плагинов, `OrganizerCore`, профиля, UI;
   - `app.run()` — главное окно;
   - при `RestartExitCode` — сброс и повтор.

### 4.2 Инстансы

`InstanceManager`:

- **portable** — `ModOrganizer.ini` лежит рядом с `ModOrganizer.exe` (текущий случай, `E:\MO2`);
- **global** — инстансы в `%LOCALAPPDATA%\ModOrganizer`.

`OrganizerCore::bootstrap()`:

- создаёт `mods/`, `profiles/`, `downloads/`, `overwrite/`;
- проверяет symlink’и;
- чистит старые crash dumps;
- логирует наличие `.dmp`.

### 4.3 Загрузка профиля

`OrganizerCore::setCurrentProfile()`:

- находит папку профиля (с исправлением регистра);
- создаёт `Profile`;
- `ModList::setProfile()`;
- активирует/деактивирует archive invalidation;
- сохраняет выбранный профиль в настройках;
- подключает сигналы изменения статуса модов.

### 4.4 Refresh

`OrganizerCore::refresh(saveChanges)`:

1. `writeModlistNow(true)` — сохранить изменения.
2. `updateModInfoFromDisc()` — перечитать `meta.ini`.
3. `Profile::refreshModStatus()` — перечитать `modlist.txt`.
4. `refreshDirectoryStructure()` — запустить `DirectoryRefresher`.
5. После готовности дерева — `refreshLists()`:
   - `refreshESPList(true)`;
   - `refreshBSAList()`.

### 4.5 Запуск

`OrganizerCore::beforeRun()`:

1. `saveCurrentProfile()`.
2. Ждёт завершения `m_DirectoryUpdate`.
3. `writeModlistNow(true)`.
4. Вызывает `onAboutToRun` — плагин может отменить запуск.
5. `m_USVFS.updateMapping(fileMapping(profile, customOverwrite))`.
6. `m_USVFS.updateForcedLibraries(...)`.

`ProcessRunner`:

- `spawn::startBinary()` с инжектом USVFS;
- ожидание процесса;
- `afterRun()`:
  - для `FileTime`-игр удаляет `loadorder.txt`;
  - `refreshDirectoryStructure()`;
  - `refreshESPList(true)`;
  - `savePluginList()`;
  - `m_FinishedRun(...)`.

---

## 5. Модель данных и форматы

### 5.1 Папки инстанса

```text
E:\MO2\
  mods\<mod>\meta.ini + файлы
  profiles\<profile>\...
  downloads\*.meta
  overwrite\...
  categories.dat
  ModOrganizer.ini
```

### 5.2 Типы модов

| Тип | Признак | Поведение |
|---|---|---|
| `regular` | обычная папка в `mods/` | приоритет задаётся пользователем |
| `overwrite` | папка `overwrite` | всегда последний по приоритету, файлы инструментов |
| `backup` | имя с суффиксом/спец. формат | выше обычных модов, служебный |
| `foreign` | DLC, CC, файлы вне MO2 | отрицательный приоритет, `*` в modlist |
| `separator` | имя `..._separator` | виртуальная строка, файлов нет |

### 5.3 Файлы профиля

| Файл | Формат | Назначение |
|---|---|---|
| `modlist.txt` | UTF-8, строки `+`/`-`/`*` | включённость и порядок модов |
| `plugins.txt` | системная кодировка, `*` = active | активные плагины в порядке загрузки |
| `loadorder.txt` | текст | полный порядок плагинов |
| `lockedorder.txt` | `имя\|приоритет` | «прибитые» плагины |
| `archives.txt` | текст | активные BSA/BA2 |
| `initweaks.ini` | INI | слитые INI-твики модов |
| `settings.ini` | INI | LocalSaves, LocalSettings, ArchiveInvalidation |
| `skyrim.ini`, `skyrimprefs.ini`, `skyrimcustom.ini` | INI | профильные INI |

### 5.4 `meta.ini`

Хранится в каждом моде. Основные поля:

```ini
[General]
gameName=SkyrimSE
modid=152264
version=1.0.0
newestVersion=1.0.0
category="-1,"
nexusFileStatus=1
installationFile=...
repository=Nexus
ignoredVersion=
comments=
notes=
nexusDescription=...
url=
hasCustomURL=false
lastNexusQuery=...
lastNexusUpdate=...
nexusLastModified=...
nexusCategory=33
converted=false
validated=false
color=@Variant(...)
endorsed=0
tracked=0

[installedFiles]
size=0
```

Важно: `meta.ini` — это QSettings INI. Там встречаются `@ByteArray(...)`, `@Variant(...)` и экранирование. Для совместимости нужен парсер/писатель, понимающий эти конструкции.

### 5.5 Приоритеты модов — критично

В MO2:

- приоритет `0` — верх списка (самый низкий);
- чем больше число, тем ниже мод в списке и тем выше его приоритет;
- мод ниже **перезаписывает** мод выше.

`modlist.txt` записан **в обратном порядке относительно UI**:

- первая строка — самый высокий приоритет (низ списка);
- последняя строка — самый низкий приоритет (верх списка).

В коде:

- `Profile::refreshModStatus()` читает строки, присваивает индекс, затем инвертирует: `priority = numKnownMods - index - 1`;
- `Profile::doWriteModlist()` идёт по `m_ModIndexByPriority` в обратном порядке (`crbegin()`), то есть пишет высокий приоритет первым.

Если парсить/генерировать `modlist.txt` скриптом, это главный источник ошибок.

### 5.6 `plugins.txt` и `loadorder.txt`

- `plugins.txt` — активные плагины в порядке загрузки, `*` перед именем = active.
- Официальные мастера (`Skyrim.esm`, `Update.esm`, DLC, Creation Club) в `plugins.txt` **не пишутся**: `CreationGamePlugins::writePluginList()` их пропускает, игра загружает их неявно.
- `loadorder.txt` содержит полный порядок, включая мастеров; используется как fallback и для `FileTime`-игр.
- `lockedorder.txt` фиксирует приоритеты плагинов, чтобы LOOT/сортировка их не двигали.

### 5.7 `overwrite`

`overwrite/` — специальный мод, куда попадают файлы, записанные инструментами (Pandora, Reqtificator, SSEEdit Cache, Bodyslide и т.д.). В VFS он маппится последним и имеет высший приоритет. Это удобно, но может скрывать конфликты: сгенерированный файл перекрывает мод, и это не всегда очевидно.

---

## 6. Алгоритмы

### 6.1 Построение дерева

`DirectoryRefresher`:

1. `setMods()` получает `(name, path, priority)` для включённых модов.
2. `refresh()` создаёт корень `data`.
3. Добавляет `data` игры и `secondaryDataDirectories`.
4. Сортирует моды по приоритету.
5. `addMultipleModsFilesToStructure()` запускает пул потоков.
6. Каждый поток вызывает `DirectoryEntry::addFromOrigin(walker, ...)`.
7. Если включён `archiveParsing`, добавляет BSA/BA2 через `addFromAllBSAs()`.
8. `cleanStructure()` удаляет `meta.ini`, `readme.txt`, `fomod/`.
9. `sortOrigins()` сортирует альтернативы по приоритету.

`DirectoryEntry` / `FileEntry`:

- `DirectoryEntry` — узел дерева (имя, родитель, подкаталоги, файлы);
- `FileEntry` — файл с основным `OriginID` и списком альтернатив;
- `FilesOrigin` — мод/источник с приоритетом;
- `FileRegister` — глобальный реестр файлов.

### 6.2 Конфликты

`ModInfoWithConflictInfo::doConflictCheck()`:

- берёт файлы origin’а мода;
- для каждого файла смотрит альтернативные origin’ы;
- сравнивает приоритеты;
- заполняет списки `m_OverwriteList`, `m_OverwrittenList`, `m_Archive...`;
- выставляет флаги:
  - `FLAG_CONFLICT_OVERWRITE`;
  - `FLAG_CONFLICT_OVERWRITTEN`;
  - `FLAG_CONFLICT_MIXED`;
  - `FLAG_CONFLICT_REDUNDANT`;
  - archive/loose-варианты.

В UI это иконки и колонка Conflicts.

### 6.3 VFS-маппинги

`OrganizerCore::fileMapping(profileName, customOverwrite)`:

1. Ждёт готовности дерева.
2. Для каждого включённого мода:
   - для каждого `dataMap` игры (`getModMappings()`);
   - если папка существует, добавляет `{source, target, isDir=true, createTarget}`.
3. Если `customOverwrite` задан и не включён — ошибка.
4. LocalSavegames — добавляет маппинги сохранений.
5. `overwrite` — добавляет последним.
6. `IPluginFileMapper` — дополнительные маппинги от плагинов.

`OrganizerCore::fileMapping(dataPath, relPath, base, entry, createDestination)`:

- рекурсивно обходит дерево;
- для файлов: `{source, target, false, false}`;
- для каталогов: `{source, target, true, writeDestination}`;
- `writeDestination` = `(base == directoryEntry) && (origin == createDestination)`.

### 6.4 USVFS

`UsvfsConnector`:

- `updateMapping(mapping)` — очищает и заново создаёт VFS;
- `updateParams(...)` — логи, crash dumps, задержка, blacklist, skip-списки;
- `updateForcedLibraries(...)` — принудительная загрузка DLL.

`spawn::startBinary()`:

- `CreateProcess` с инжектом;
- дочерние процессы наследуют VFS;
- 32-битные процессы идут через `usvfs_proxy_x86`.

### 6.5 Порядок плагинов

`PluginList::refresh()`:

- сканирует `.esp`, `.esm`, `.esl` в дереве;
- читает мастеров через `esptk`;
- определяет light/medium/blueprint;
- учитывает `primaryPlugins`, `enabledPlugins`, `DLCPlugins`, `CCPlugins`;
- применяет `lockedorder.txt`;
- строит `priority` и `loadOrder`.

`LoadOrderMechanism`:

- `PluginsTxt` — Skyrim SE, Fallout 4, Starfield;
- `FileTime` — старые игры (Morrowind, Oblivion, Fallout 3/NV);
- `None` — без порядка.

### 6.6 Установка

`InstallationManager::install()`:

1. Проверяет расширение архива.
2. Читает `.meta` (Nexus metadata), если есть.
3. Угадывает имя мода.
4. Открывает архив через `mo2-archive`.
5. Запускает установщики-плагины по приоритету.
6. `doInstall()`:
   - `testOverwrite()` — merge/reinstall/backup;
   - извлекает файлы;
   - пишет `meta.ini` (`installedFiles`, версия, Nexus ID, категории).
7. `postInstallCleanup()`.

### 6.7 Загрузки/Nexus

`DownloadManager`:

- `addNXMDownload(url)`;
- `startDownload(reply, info)`;
- пауза/возобновление/отмена;
- `.meta` рядом с файлом;
- MD5, размер, статус;
- `markInstalled()`.

`NexusInterface`:

- OAuth через Qt NetworkAuth;
- запросы description/mod info/files/download URL;
- endorsements, tracking;
- кэш.

### 6.8 Сохранения и INI

- `SavesTab`, `SaveGameInfo`, `GamebryoSaveGame`;
- локальные сохранения через `LocalSavegames`;
- `Profile::createTweakedIniFile()`:
  - сливает INI-твики модов в `initweaks.ini`;
  - добавляет `bInvalidateOlderFiles=1`;
- `DataArchives` пишет список BSA/BA2 в `skyrim.ini`.

---

## 7. Функциональный паритет: чеклист

### Инстансы

- [ ] portable-инстанс рядом с exe
- [ ] global-инстансы в `%LOCALAPPDATA%`
- [ ] выбор инстанса при старте
- [ ] несколько профилей
- [ ] `--instance`, `--profile`, `--pick`, `--multiple`

### Моды

- [ ] установка из архива
- [ ] включение/выключение
- [ ] приоритет и drag&drop
- [ ] категории
- [ ] фильтры
- [ ] разделители
- [ ] цветовые метки
- [ ] конфликты и их иконки
- [ ] `overwrite`
- [ ] backup/merge при переустановке
- [ ] foreign-моды (DLC/CC)
- [ ] `meta.ini` (чтение/запись)
- [ ] `installedFiles`
- [ ] Nexus ID/версия/обновления

### Профили

- [ ] `modlist.txt` (обратный порядок!)
- [ ] `plugins.txt` (без официальных мастеров)
- [ ] `loadorder.txt`
- [ ] `lockedorder.txt`
- [ ] `archives.txt`
- [ ] `initweaks.ini`
- [ ] `settings.ini`
- [ ] профильные INI
- [ ] LocalSaves / LocalSettings
- [ ] archive invalidation

### Плагины

- [ ] ESP/ESM/ESL
- [ ] мастера
- [ ] light/medium/blueprint
- [ ] `PluginsTxt` и `FileTime`
- [ ] LOOT-сортировка
- [ ] locked order
- [ ] связь плагина с модом
- [ ] BSA/BA2, привязанные к плагину

### Архивы

- [ ] BSA/BA2 чтение
- [ ] список активных архивов
- [ ] запись в INI
- [ ] archive invalidation
- [ ] опциональный парсинг содержимого
- [ ] конфликты loose vs archive

### Установщики

- [ ] FOMOD
- [ ] BAIN
- [ ] wizard
- [ ] manual
- [ ] quick
- [ ] bundle
- [ ] OMOD
- [ ] 7z/zip/rar
- [ ] пароли к архивам

### Загрузки/Nexus

- [ ] `nxm://`
- [ ] OAuth
- [ ] download manager
- [ ] pause/resume/cancel
- [ ] MD5
- [ ] `.meta`
- [ ] проверка обновлений
- [ ] endorsements/tracking

### Запуск

- [ ] произвольные exe
- [ ] аргументы/рабочая папка
- [ ] forced libraries
- [ ] Steam AppID
- [ ] blacklist
- [ ] ожидание завершения
- [ ] refresh после игры
- [ ] `onAboutToRun` / `onFinishedRun`

### Сохранения/INI

- [ ] список сохранений
- [ ] SKSE co-save
- [ ] перенос сохранений
- [ ] локальные сохранения
- [ ] INI-твики
- [ ] `bInvalidateOlderFiles`

### UI

- [ ] левая панель модов
- [ ] правая панель плагинов
- [ ] вкладки Plugins/Archives/Downloads/Saves/Data
- [ ] фильтры
- [ ] категории
- [ ] drag&drop
- [ ] иконки конфликтов
- [ ] диалог мода (Files/Conflicts/ESPs/Images/Nexus/Categories)
- [ ] preview
- [ ] встроенный браузер (опционально)
- [ ] темы
- [ ] переводы
- [ ] туториалы

### Диагностика/CLI

- [ ] crash dumps
- [ ] логи
- [ ] `IPluginDiagnose`
- [ ] `run`, `refresh`, `download`, `reload-plugin`, `crashdump`, `launch`

### Плагины/API

- [ ] C++-интерфейсы (или их Rust-аналоги)
- [ ] game features
- [ ] Python-плагины
- [ ] настройки плагинов
- [ ] события профиля/запуска

---

## 8. Плагинная система

### 8.1 C++-интерфейсы

Плагин — это Qt-плагин, реализующий `IPlugin` и один или несколько интерфейсов:

| Интерфейс | Назначение |
|---|---|
| `IPluginGame` | поддержка игры |
| `IPluginTool` | вкладка/кнопка инструмента |
| `IPluginInstaller` | установщик |
| `IPluginInstallerCustom` | кастомный установщик |
| `IPluginInstallerSimple` | простой установщик |
| `IPluginPreview` | превью файлов |
| `IPluginDiagnose` | проблемы и guarded fix |
| `IPluginFileMapper` | дополнительные VFS-маппинги |
| `IPluginModPage` | страница мода |
| `IPluginProxy` | загрузка плагинов другого типа |

`IOrganizer` даёт:

- `modList()`, `pluginList()`, `profile()`;
- `downloadManager()`, `executablesList()`;
- `gameFeatures()`;
- `onAboutToRun`, `onFinishedRun`, `onProfileChanged`, `onNextRefresh`;
- `persistent()` / `setPersistent()`;
- `startApplication()`;
- `resolvePath()`, `findFiles()`, `getFileOrigins()`.

### 8.2 Game features

Игровая логика регистрируется как `GameFeature`:

- `GamePlugins`;
- `DataArchives`;
- `ScriptExtender`;
- `ModDataChecker`;
- `ModDataContent`;
- `LocalSavegames`;
- `BSAInvalidation`;
- `UnmanagedMods`;
- `SaveGameInfo`.

Это хороший образец для Rust: `trait GameFeature` + `dyn`/enum, регистрация по игре.

### 8.3 Python-плагины

`plugin_python.dll` + `mobase` (pybind11):

- плагин — `.py` файл или папка с `__init__.py` в `plugins/`;
- прокси создаёт Python-объекты, реализующие те же интерфейсы;
- загрузка/выгрузка через `PythonRunner`.

Для Rust: `pyo3` — самый дешёвый способ сохранить экосистему Python-плагинов.

### 8.4 Совместимость с существующими плагинами

C++/Qt ABI не совместим с Rust-хостом напрямую. Варианты:

1. **Out-of-process plugin host** — отдельный C++ процесс/библиотека, совместимая с MO2, общается с Rust-ядром по IPC. Сохраняет экосистему, но сложно и медленно.
2. **C ABI** — стабильный C-интерфейс для новых плагинов; существующие C++ плагины требуют обёрток.
3. **Python first** — `pyo3`, переписать популярные Python-плагины.
4. **Нативно на Rust** — переписать необходимые плагины.

Рекомендация для v1: Python + нативные Rust-плагины. C++-мост — только если совместимость с существующими плагинами критична.

---

## 9. USVFS

### 9.1 Что делает

USVFS перехватывает файловые API Windows и подменяет пути для процессов, запущенных через MO2. Он не создаёт symlink’и и не требует прав администратора.

Перехватываются, в частности:

- `CreateFileW/A`;
- `FindFirstFileW/A`, `FindNextFile`;
- `GetFileAttributesW/A`, `GetFileAttributesEx`;
- `CreateProcessW`;
- `LoadLibraryW/A`;
- `NtCreateFile`, `NtQueryDirectoryFile` (ntdll).

### 9.2 C API

USVFS предоставляет C API (`usvfs.h`):

```c
usvfsCreateVFS(const usvfsParameters*);
usvfsVirtualLinkFile(source, destination, flags);
usvfsVirtualLinkDirectoryStatic(source, destination, flags);
usvfsCreateProcessHooked(...);
usvfsAddSkipFileSuffix(...);
usvfsAddSkipDirectory(...);
usvfsBlacklistExecutable(...);
usvfsForceLoadLibrary(...);
usvfsGetVFSProcessList2(...);
```

Флаги:

- `LINKFLAG_FAILIFEXISTS`;
- `LINKFLAG_MONITORCHANGES`;
- `LINKFLAG_CREATETARGET`;
- `LINKFLAG_RECURSIVE`;
- `LINKFLAG_FAILIFSKIPPED`.

### 9.3 Практический путь для Rust

**Этап 1 — переиспользовать `usvfs_x64.dll`:**

- сгенерировать маппинги в Rust;
- вызвать `usvfsCreateVFS`;
- для каждого маппинга — `usvfsVirtualLinkFile` или `usvfsVirtualLinkDirectoryStatic`;
- запустить процесс через `usvfsCreateProcessHooked`;
- не переписывать хуки.

Это даёт совместимость и снижает риск. Минус — зависимость от C++ DLL и её модели памяти.

**Этап 2 — нативная реализация (опционально):**

- `retour`/`detour` для inline-хуков;
- `windows`/`windows-sys` для Win32;
- собственная redirection tree;
- тесты на реальных играх и антивирусах.

Нативная реализация — самая рискованная часть проекта. Начинать с переиспользования USVFS.

### 9.4 Ограничения

- VFS виден только процессам, запущенным через MO2, и их детям.
- Антивирусы могут реагировать на инжект.
- 32-битные процессы требуют прокси.
- Некоторые DRM/античиты могут конфликтовать.
- USVFS добавляет накладные расходы на файловые операции.

---

## 10. Память: где тратится и что измерять

### 10.1 Гипотезы о потребителях

Без профилирования это только гипотезы. Вероятные потребители:

1. **Qt6 + WebEngine** — если открыт встроенный браузер, это может быть доминирующий потребитель.
2. **Qt UI** — модели, иконки, pixmap’ы, стили, переводы.
3. **Плагины** — каждая DLL со своей кучей; Python-рантайм.
4. **Дерево файлов** — на каждый файл: `std::wstring`, `boost::shared_ptr`, `std::map`/`std::set`, альтернативы origin’ов.
5. **Метаданные модов** — `meta.ini`, описания Nexus, категории, иконки, preview.
6. **Кэши конфликтов** — множества индексов на мод.
7. **Список загрузок** — метаданные, иконки.
8. **Логи**.
9. **USVFS** — shared memory с деревом маппингов в каждом процессе.
10. **Дублирование путей** — строки путей в origin’ах и маппингах.

### 10.2 Что измерять

Сценарии:

- idle после старта;
- после refresh;
- пик во время refresh;
- с открытым браузером;
- с 2k модов;
- при запущенной игре (отдельный процесс).

Метрики:

- private bytes;
- working set;
- committed;
- количество аллокаций;
- пик heap;
- время refresh.

Инструменты:

- VMMap;
- Windows Performance Recorder/Analyzer;
- `GetProcessMemoryInfo`;
- `dhat` (Rust);
- статистика `mimalloc`.

### 10.3 Ориентиры

Цифры ниже — **предварительные**, их нужно подтвердить baseline-измерениями:

- idle: < 100–150 МБ;
- 2k модов: < 300–500 МБ;
- пик refresh: < 800 МБ–1 ГБ;
- без WebEngine — существенно ниже.

Не обещать цифры до измерений.

---

## 11. Предлагаемая архитектура на Rust

### 11.1 Workspace

```text
mo2-rust/
  Cargo.toml
  crates/
    mo2-core/          # домен: инстансы, моды, профили, приоритеты
    mo2-vfs/           # overlay-дерево + мост к USVFS
    mo2-archive/       # BSA/BA2/7z/zip/rar
    mo2-plugin-api/    # C ABI / Rust API / PyO3
    mo2-games/         # игровые определения
    mo2-installers/    # FOMOD/BAIN/wizard/...
    mo2-nexus/         # API/OAuth/downloads
    mo2-cli/           # headless CLI
    mo2-gui/           # UI
  docs/
```

### 11.2 Доменная модель

Использовать `u32`-идентификаторы вместо указателей:

```rust
#[derive(Copy, Clone, Eq, PartialEq, Hash)]
pub struct ModId(u32);

#[derive(Copy, Clone, Eq, PartialEq, Hash)]
pub struct OriginId(u32);

#[derive(Copy, Clone, Eq, PartialEq, Hash)]
pub struct NodeId(u32);

#[derive(Copy, Clone, Eq, PartialEq, Hash)]
pub struct NameId(u32);
```

```rust
pub struct ModStore {
    mods: Vec<Mod>,
    names: StringInterner,
}

pub struct Mod {
    pub name: NameId,
    pub root: Arc<Path>,
    pub kind: ModKind,
    pub priority: i32,
    pub enabled: bool,
    pub meta: Meta,
}

pub enum ModKind {
    Regular,
    Overwrite,
    Backup,
    Foreign,
    Separator,
}
```

```rust
pub struct DirectoryTree {
    nodes: Vec<Node>,
    files: Vec<FileEntry>,
    names: StringInterner,
}

pub struct Node {
    pub name: NameId,
    pub parent: Option<NodeId>,
    pub children: SmallVec<[NodeId; 8]>,
    pub files: SmallVec<[FileId; 8]>,
}

pub struct FileEntry {
    pub name: NameId,
    pub origins: SmallVec<[OriginId; 2]>, // по убыванию приоритета
    pub archive: Option<ArchiveId>,
}
```

Ключевые приёмы:

- интернирование имён (`StringInterner`) вместо `String` на каждый файл;
- `SmallVec` для типичных маленьких списков;
- `bitflags` для флагов;
- `IndexMap`/`HashMap` с `ahash` для поиска, `Vec` для обхода;
- арены (`bumpalo`, `typed-arena`) для refresh;
- `Arc<str>`/`Box<str>` для неизменяемых строк;
- не хранить `PathBuf` на каждый файл; хранить `OriginId + NameId` и собирать путь только при маппинге.

### 11.3 VFS-слой

```rust
pub struct Mapping {
    pub origin: OriginId,
    pub target: TargetId,
    pub rel_path: NameId,
    pub is_dir: bool,
    pub create_target: bool,
}
```

Материализовать `source`/`target` в `Vec<u16>` только при вызове USVFS. Это экономит память на дублировании путей.

Этапы:

1. Rust строит overlay-дерево.
2. Rust генерирует маппинги.
3. `mo2-vfs` вызывает C API USVFS.
4. `mo2-vfs` запускает процесс.

### 11.4 UI

Варианты:

| Вариант | Память | Паритет | Сложность |
|---|---|---|---|
| `egui` | низкая | средний | низкая |
| `iced` | низкая/средняя | хороший | средняя |
| `slint` | низкая | хороший | средняя |
| `tauri` (WebView2) | высокая | высокий | средняя |
| Qt через FFI | высокая | максимальный | высокая |

Рекомендация: начать с `egui` или `iced` для вертикального среза; Qt/WebEngine не использовать, если цель — память.

Обязательные элементы:

- виртуализированные списки модов/плагинов;
- drag&drop;
- иконки и цвета;
- фильтры;
- вкладки;
- диалоги;
- preview;
- настройки.

### 11.5 Плагины

- Python — через `pyo3` (высокая ценность, низкая цена).
- Нативные Rust-плагины — через `trait Plugin` + `abi_stable`/C ABI.
- C++-совместимость — отдельный out-of-process host, если понадобится.

### 11.6 Форматы

- `modlist.txt` — UTF-8, обратный порядок.
- `plugins.txt` — системная кодировка, без официальных мастеров.
- `meta.ini` — QSettings INI (`@ByteArray`, `@Variant`, escaping).
- `ModOrganizer.ini` — QSettings INI.
- `loadorder.txt`, `lockedorder.txt`, `archives.txt`.
- Атомарная запись: temp + rename (аналог `SafeWriteFile`).

### 11.7 Конкурентность

- `rayon` для параллельного обхода модов.
- `crossbeam` для каналов.
- `parking_lot` для локов.
- Построение нового дерева в фоне, затем атомарная замена.
- CancellationToken для отмены refresh.
- Прогресс и ошибки — через события.

### 11.8 Аллокатор

- `mimalloc` или `rpmalloc` как global allocator.
- `dhat` для профилирования.
- Избегать частых `Vec`-реаллокаций: `with_capacity`, `reserve`.
- Не использовать `String` там, где хватит `NameId`.

---

## 12. План миграции

### Phase 0 — Baseline

- Измерить MO2: idle, refresh, peak, с браузером и без.
- Собрать фикстуры: реальный профиль, `modlist.txt`, `plugins.txt`, `meta.ini`.
- Зафиксировать эталонное дерево/маппинги MO2 для сравнения.

### Phase 1 — Headless core

- Читать инстанс, профиль, моды, `meta.ini`.
- Строить дерево и маппинги.
- CLI: `mo2-core inspect`, `mo2-core mapping --json`.
- Differential-тест против MO2.

### Phase 2 — VFS launch

- Мост к USVFS C API.
- Запуск Skyrim SE через VFS.
- Проверка: игра видит моды, `Data` не изменена.

### Phase 3 — Установка и архивы

- 7z/zip/rar.
- FOMOD, BAIN, wizard, manual, quick.
- `meta.ini`, `installedFiles`.
- BSA/BA2.

### Phase 4 — UI MVP

- Список модов, список плагинов, вкладки.
- Включение/выключение, приоритеты.
- Конфликты.
- Настройки.

### Phase 5 — Nexus/downloads/saves/INI

- `nxm://`, OAuth, download manager.
- Сохранения, локальные сохранения.
- INI-твики, archive invalidation.

### Phase 6 — Плагины

- Python через `pyo3`.
- Нативные Rust-плагины.
- C++-мост при необходимости.

### Phase 7 — Паритет и оптимизация

- Все игры, которые нужны.
- LOOT.
- Диагностика, crash dumps.
- Профилирование памяти.
- Полировка UI.

### Вертикальный срез

Первый реальный срез: **Skyrim SE + один профиль + список модов + VFS + запуск игры**. Это докажет жизнеспособность раньше, чем будет написана половина UI.

---

## 13. Тестирование и приёмка

### Golden tests

- Парсинг реального `modlist.txt` → приоритеты.
- Парсинг `plugins.txt` → load order.
- Построение дерева → сравнение с эталоном MO2.
- Генерация маппингов → сравнение с MO2.

### Differential testing

- Запустить MO2 и Rust-ядро на одном инстансе.
- Сравнить:
  - дерево файлов;
  - конфликты;
  - `modlist.txt` после записи;
  - `plugins.txt` после записи;
  - VFS-маппинги.

### Property tests

- Приоритеты: перестановка модов не теряет и не дублирует файлы.
- Инверсия `modlist.txt`: чтение → запись → чтение идемпотентно.
- `plugins.txt`: официальные мастера не попадают в файл.

### Fuzz

- INI-парсеры (`meta.ini`, `ModOrganizer.ini`).
- BSA/BA2.
- ESP/ESM/ESL.
- FOMOD XML.

### Integration

- Запуск игры через VFS.
- Проверка, что `Data` не изменена.
- Проверка логов.
- Проверка 32-битных процессов.

### Performance

- 1746 модов / 1602 включено / 1313 плагинов.
- Время refresh.
- Время построения дерева.
- Время генерации маппингов.
- Память: idle, peak, after refresh.

---

## 14. Риски и открытые вопросы

### Риски

1. **Плагинная экосистема** — C++/Qt ABI не совместим с Rust.
2. **UI-паритет** — MO2 имеет много мелких функций, которые сложно повторить.
3. **USVFS** — переписывание хуков рискованно; лучше переиспользовать.
4. **QSettings INI** — `@ByteArray`, `@Variant`, escaping.
5. **BSA/BA2/ESP** — форматы сложные; возможно, использовать существующие C++ библиотеки через FFI.
6. **LOOT** — сортировка и правила; можно вызывать `lootcli`.
7. **Лицензия** — MO2 под GPLv3; при копировании кода лицензия наследуется. Нужна юридическая проверка, если планируется clean-room.
8. **Scope creep** — соблазн сразу переписать всё.

### Открытые вопросы

- Какой UI-стек: `egui`, `iced`, `slint`, Qt?
- Нужна ли совместимость с существующими C++-плагинами?
- Переиспользовать USVFS или писать свой?
- Какие игры в v1?
- Нужна ли кроссплатформенность?
- Как относиться к GPLv3 и clean-room?
- Нужен ли LOOT внутри или через CLI?
- Как хранить кэши: файлы, mmap, SQLite?

---

## 15. Текущая реализация (Phase 1)

Собран workspace:

```text
mo2-rust/
  crates/
    mo2-formats/   # modlist, plugins, loadorder, lockedorder, archives, QSettings INI, meta.ini
    mo2-core/      # Instance, ProfileSnapshot, приоритеты, порядок плагинов, статистика
    mo2-cli/       # бинарь `mo2`: inspect / mods / plugins / roundtrip
    mo2-gui/       # бинарь `mo2-gui`: ранний read-only UI на egui/eframe
  scripts/         # measure-mo2.ps1, collect-fixtures.ps1
  fixtures/        # реальные файлы профиля + выборка meta.ini + summary.json
```

Что уже проверено на `E:\MO2` (профиль `Default`):

- `modlist.txt`: 1745 строк, round-trip с сохранением CRLF.
- `plugins.txt`: 1314 строк (1313 активных), round-trip с сохранением LF.
- `loadorder.txt`: 1324 строки; плагины, отсутствующие в `plugins.txt`, помечаются как неявно активные (официальные мастера).
- `archives.txt`: 334 архива.
- Все INI (`settings.ini`, `initweaks.ini`, `skyrim.ini`, `skyrimprefs.ini`, `skyrimcustom.ini`) прошли round-trip.

Семантика приоритетов, зафиксированная в коде:

- первая строка `modlist.txt` → `priority = n - 1` (высший);
- последняя строка → `priority = 0` (низший);
- UI показывает обратный порядок: низший сверху, высший снизу;
- `overwrite` в файле не хранится и получает высший приоритет;
- foreign-моды, отсутствующие в файле, получают отрицательный приоритет и затем сдвигаются.

Числа в этом документе — снимок на 2026-11-30. CLI и скрипты всегда читают актуальные значения из инстанса.

---

## Приложение A. Карта исходников

| Файл | Что смотреть |
|---|---|
| `src/main.cpp` | старт, CLI, single instance, цикл рестарта |
| `src/organizercore.cpp` | bootstrap, refresh, fileMapping, beforeRun/afterRun |
| `src/profile.cpp` | modlist, приоритеты, INI, saves |
| `src/modlist.cpp` | модель модов, drag&drop, конфликты |
| `src/pluginlist.cpp` | ESP/ESL, load order, locked order |
| `src/directoryrefresher.cpp` | построение дерева, потоки, BSA |
| `src/shared/directoryentry.cpp` | узлы дерева, origin’ы, файлы |
| `src/modinfowithconflictinfo.cpp` | конфликты |
| `src/installationmanager.cpp` | установка, meta.ini |
| `src/downloadmanager.cpp` | загрузки |
| `src/plugincontainer.cpp` | загрузка плагинов |
| `src/organizerproxy.cpp` | фасад IOrganizer |
| `src/usvfsconnector.cpp` | связь с USVFS |
| `src/processrunner.cpp` | запуск процессов |
| `src/instancemanager.cpp` | portable/global |
| `src/settings.cpp` | настройки |
| `src/nexusinterface.cpp` | Nexus API |
| `src/spawn.cpp` | CreateProcess + инжект |

### Полезные функции

- `OrganizerCore::fileMapping(profileName, customOverwrite)`
- `OrganizerCore::fileMapping(dataPath, relPath, base, entry, createDestination)`
- `Profile::refreshModStatus()`
- `Profile::doWriteModlist()`
- `DirectoryRefresher::refresh()`
- `DirectoryRefresher::addMultipleModsFilesToStructure()`
- `ModInfoWithConflictInfo::doConflictCheck()`
- `CreationGamePlugins::writePluginList()`
- `PluginList::refresh()`
- `InstallationManager::install()`
- `ProcessRunner::runBinary()`
- `spawn::startBinary()`

---

## Приложение B. Ссылки и команды

### Репозитории

- https://github.com/ModOrganizer2/modorganizer
- https://github.com/ModOrganizer2/modorganizer-uibase
- https://github.com/ModOrganizer2/usvfs
- https://github.com/ModOrganizer2/modorganizer-game_gamebryo
- https://github.com/ModOrganizer2/modorganizer-game_skyrimSE
- https://github.com/ModOrganizer2/modorganizer-plugin_python
- https://github.com/ModOrganizer2/mob

### Сборка MO2

Через `mob`:

```text
https://github.com/ModOrganizer2/mob
```

### USVFS C API

- `include/usvfs/usvfs.h`
- `include/usvfs/usvfsparameters.h`

### Проверка версии

- `E:\MO2\ModOrganizer.ini` → `version=2.5.2`
- `E:\MO2\logs\usvfs*.log` → `usvfs dll 0.5.6.1`

---

## Приложение C. Глоссарий

| Термин | Значение |
|---|---|
| **Инстанс** | отдельная установка MO2 с играми, модами и профилями |
| **Профиль** | набор модов, плагинов, INI и сохранений |
| **Мод** | папка в `mods/` с файлами и `meta.ini` |
| **Плагин** | ESP/ESM/ESL, загружаемый игрой |
| **Origin** | источник файла: мод + приоритет |
| **Overlay** | виртуальное наложение файлов |
| **VFS** | виртуальная файловая система |
| **USVFS** | конкретная реализация VFS в MO2 |
| **Overwrite** | папка для файлов, записанных инструментами |
| **Foreign** | мод вне управления MO2 (DLC/CC) |
| **Separator** | виртуальная строка-разделитель |
| **ESL** | light-плагин (0xFE) |
| **BA2/BSA** | архивы Bethesda |
| **FOMOD** | формат установщика |
| **NXM** | протокол ссылок Nexus |
| **LOOT** | сортировщик плагинов |

---

## Итог

Переписывание MO2 на Rust — это в первую очередь **сохранение поведения и форматов**, а не замена каждого C++-класса. Разумный путь:

1. Headless-ядро на Rust с совместимыми форматами.
2. VFS через существующий USVFS C API.
3. Постепенный UI на лёгком нативном стеке.
4. Python-плагины через `pyo3`.
5. Нативные Rust-плагины и игры по мере необходимости.

Главные технические ловушки: обратный `modlist.txt`, `plugins.txt` без официальных мастеров, QSettings INI и USVFS. Главные организационные риски: плагинная экосистема, UI-паритет и расползание объёма.
