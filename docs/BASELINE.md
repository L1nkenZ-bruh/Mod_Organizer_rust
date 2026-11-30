# Baseline: как измерять память и время

> Без этих замеров нельзя утверждать, что Rust-версия «меньше ест памяти».
> Все цифры — в `docs/baseline-mo2.md`, с датой, версией и профилем.

---

## Что измеряем

| Метрика | Почему |
|---|---|
| **Private Bytes** | основная память процесса, то, что реально занято |
| **Working Set** | физическая память, включая разделяемые страницы |
| **Commit** | сколько зарезервировано в pagefile |
| **Peak Working Set** | пик, важен для refresh |
| **Время refresh** | сколько длится построение дерева |
| **Время старта** | от запуска до готового UI |
| **Число потоков** | косвенно про refresh и USVFS |

---

## Сценарии

1. **Idle** — MO2 запущен, профиль загружен, ничего не делаем 60 секунд.
2. **Refresh** — нажать Refresh, замерить пик и время.
3. **С браузером** — открыть встроенный браузер на странице Nexus.
4. **Большой профиль** — 1746 модов / 1602 включено / 1313 плагинов.
5. **После запуска игры** — MO2 в фоне, игра запущена.
6. **С Python-плагинами** — включены `ModSizeAnalyzer`, FNIS-тулы и т.д.

---

## PowerShell: снять метрики процесса

```powershell
param(
    [string]$ProcessName = "ModOrganizer",
    [int]$Seconds = 60,
    [int]$IntervalMs = 1000
)

$proc = Get-Process -Name $ProcessName -ErrorAction Stop
$samples = @()
$deadline = (Get-Date).AddSeconds($Seconds)

while ((Get-Date) -lt $deadline) {
    $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
    if (-not $p) { break }
    $samples += [pscustomobject]@{
        Time        = Get-Date
        PrivateMB   = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
        WorkingMB   = [math]::Round($p.WorkingSet64 / 1MB, 1)
        PeakMB      = [math]::Round($p.PeakWorkingSet64 / 1MB, 1)
        Threads     = $p.Threads.Count
        Handles     = $p.HandleCount
    }
    Start-Sleep -Milliseconds $IntervalMs
}

$samples | Format-Table -AutoSize
$samples | Measure-Object PrivateMB -Average -Maximum -Minimum
$samples | Measure-Object WorkingMB -Average -Maximum -Minimum
```

Сохранить в CSV:

```powershell
$samples | Export-Csv -NoTypeInformation -Path "baseline-idle.csv"
```

---

## PowerShell: пик памяти во время refresh

Refresh запускается вручную. Скрипт опрашивает процесс чаще (200 мс) и ловит максимум:

```powershell
$proc = Get-Process -Name "ModOrganizer" -ErrorAction Stop
$peak = 0
$sw = [System.Diagnostics.Stopwatch]::StartNew()

while ($sw.Elapsed.TotalSeconds -lt 300) {
    $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
    if (-not $p) { break }
    $mb = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
    if ($mb -gt $peak) { $peak = $mb }
    Start-Sleep -Milliseconds 200
    if ($sw.Elapsed.TotalSeconds -gt 10 -and $mb -lt ($peak * 0.95)) {
        # память начала падать — refresh, вероятно, закончился
        break
    }
}

"Peak private MB: $peak"
"Elapsed sec: $($sw.Elapsed.TotalSeconds)"
```

> Точное время refresh надёжнее брать из лога MO2 (`logs/`), а не из памяти.

---

## VMMap / WPA

Для детального разбора:

- **VMMap** (Sysinternals): Private Data, Heap, Image, Mapped File, Shareable.
- **Windows Performance Recorder**: CPU + память, затем WPA.
- **`Get-Process`** — быстрый грубый срез.
- **`dotnet-counters`** — не применимо (не .NET).
- **`dhat`** — для Rust-версии, на этапе разработки.

Что искать в VMMap у MO2:

- сколько занимает Qt (Image + Heap);
- сколько — WebEngine (если открыт браузер);
- сколько — куча плагинов;
- сколько — mapped file (BSA/BA2, кэши).

---

## Фиксация результата

Формат `docs/baseline-mo2.md`:

```markdown
# Baseline MO2

- Дата: 2026-11-30
- Версия: 2.5.2
- USVFS: 0.5.6.1
- Профиль: Default
- Модов: 1746 / включено 1602
- Плагинов: 1313

| Сценарий | Private MB | Working MB | Peak MB | Время, с |
|---|---:|---:|---:|---:|
| idle | | | | |
| refresh | | | | |
| browser | | | | |
| game running | | | | |
```

---

## Правила сравнения

1. Сравнивать **только одинаковые сценарии** и одинаковый профиль.
2. Учитывать прогрев: первый refresh всегда медленнее.
3. Замерять минимум 3 раза, брать медиану.
4. Не сравнивать idle Rust с пиком MO2 — это некорректно.
5. Отдельно фиксировать, включён ли встроенный браузер.
6. Отдельно фиксировать `archive_parsing` (в текущем инстансе выключен).
7. Отдельно фиксировать `refresh_thread_count` (по умолчанию 10).
