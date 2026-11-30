# Baseline MO2

> Снимок ещё не снят: во время Phase 0 MO2 не был запущен.
> Заполнить после запуска MO2 и прогрева профиля.

## Метаданные

- Дата: —
- Версия MO2: 2.5.2
- USVFS: 0.5.6.1
- Инстанс: `E:\MO2`
- Профиль: `Default`
- Модов в `modlist.txt`: —
- Плагинов в `plugins.txt`: —
- `archive_parsing`: —
- `refresh_thread_count`: —

## Как снять

```powershell
# 1. Запустить MO2, дождаться окончания refresh, не трогать 60 секунд.
.\scripts\measure-mo2.ps1 -Label idle -Seconds 60

# 2. Нажать Refresh в MO2 и сразу запустить замер.
.\scripts\measure-mo2.ps1 -Label refresh -Seconds 180 -IntervalMs 200

# 3. Открыть встроенный браузер на странице Nexus.
.\scripts\measure-mo2.ps1 -Label browser -Seconds 60

# 4. Запустить игру через MO2, оставить MO2 в фоне.
.\scripts\measure-mo2.ps1 -Label game -Seconds 60
```

## Результаты

| Сценарий | Private MB (min/avg/max) | Working MB (min/avg/max) | Peak MB | Потоки | Время, с |
|---|---:|---:|---:|---:|---:|
| idle | — | — | — | — | — |
| refresh | — | — | — | — | — |
| browser | — | — | — | — | — |
| game | — | — | — | — | — |

## Что сравнивать с Rust

- тот же профиль и то же число модов;
- те же сценарии;
- медиана из 3 замеров;
- отдельно — пик во время refresh;
- отдельно — с браузером и без.
