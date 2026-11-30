# Fixtures

Снимок реального профиля, собранный `scripts/collect-fixtures.ps1`.

## Содержимое

- `modlist.txt`, `plugins.txt`, `loadorder.txt`, `lockedorder.txt`, `archives.txt`
- `settings.ini`, `initweaks.ini`, `skyrim.ini`, `skyrimprefs.ini`, `skyrimcustom.ini`
- `meta/` — выборка `meta.ini` (30 штук, равномерно по списку модов)
- `summary.json` — актуальные счётчики на момент сбора

## Важно

- Это **снимок**, а не контракт. Сборка меняется, числа меняются.
- `meta/` и `summary.json` в `.gitignore`: они большие и содержат метаданные модов.
- Текстовые файлы профиля можно использовать для golden-тестов парсеров.
- Скрипт только читает инстанс; в `E:\MO2` ничего не пишется.

## Пересобрать

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\collect-fixtures.ps1
```
