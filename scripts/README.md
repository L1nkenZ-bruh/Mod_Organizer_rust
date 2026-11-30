# Скрипты

## `measure-mo2.ps1`

Снимает память и потоки запущенного MO2. Не зависит от количества модов: смотрит только на процесс.

```powershell
# idle, 60 секунд
.\scripts\measure-mo2.ps1 -Label idle -Seconds 60

# refresh: нажми Refresh в MO2 и сразу запусти
.\scripts\measure-mo2.ps1 -Label refresh -Seconds 120 -IntervalMs 200

# с открытым браузером
.\scripts\measure-mo2.ps1 -Label browser -Seconds 60
```

Результат: CSV в `measurements/` + сводка (private/working/peak, потоки, handles).

## `collect-fixtures.ps1`

Копирует текстовые файлы профиля и выборку `meta.ini` в `fixtures/`. Количество модов и выборка считаются динамически.

```powershell
.\scripts\collect-fixtures.ps1
.\scripts\collect-fixtures.ps1 -Profile Default -MetaSamples 50
```

Результат:

```
fixtures/
  modlist.txt
  plugins.txt
  loadorder.txt
  lockedorder.txt
  archives.txt
  settings.ini
  initweaks.ini
  skyrim.ini
  skyrimprefs.ini
  skyrimcustom.ini
  meta/
    0001-<mod>/
      meta.ini
    ...
  summary.json
```

`summary.json` содержит актуальные счётчики: сколько модов, включённых, выключенных, foreign, плагинов и т.д.

## Правила

- Скрипты только читают инстанс. Запись в `E:\MO2` не выполняется.
- Перед замерами закрой лишние приложения, чтобы не искажать working set.
- Для сравнения с Rust-версией используй одинаковые сценарии и один и тот же профиль.
