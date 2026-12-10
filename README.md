<div align="center">

# UmaBest

**Десктоп-приложение на Rust для подбора оптимальной команды Team Trials в *Umamusume: Pretty Derby* по реальным данным вашего аккаунта**

[![Release](https://img.shields.io/github/v/release/Sigvey/UmaBest?color=10b981&label=Release)](https://github.com/Sigvey/UmaBest/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-Desktop%20GUI-f59e0b?logo=rust)](Cargo.toml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0ea5e9)](#быстрый-старт)
[![License](https://img.shields.io/github/license/Sigvey/UmaBest?color=64748b)](LICENSE)

</div>

UmaBest анализирует данные вашего аккаунта (*персонажей, карты поддержки, ветеранов, список подписок `Following`*) и базу `master.mdb` из Steam-версии игры, формируя оптимальный состав из **15 персонажей** для **Team Trials** — с готовыми сборками, колодами поддержки, навыками и подбором наследия через `uma.moe`.

> [!NOTE]
> Утилита [`umadump.exe`](https://github.com/werseter/umadump) не включена в состав репозитория и релиза — скачайте её отдельно из [оригинального репозитория werseter/umadump](https://github.com/werseter/umadump) и поместите в папку `umadump/` рядом с `UmaBest.exe`.

---

## Основные возможности

- **Карьерный симулятор и комбинаторный подбор колод без пресетов**: пошаговая оценка тренировок по официальным эффектам карт (включая `Guts`-колоды, двойные/тройные радуги `2^m` и снижение прироста выше `1200`) — 5 лучших карт аккаунта + 1 Borrow MLB Lv50 с обложками `2×3` и поиском доноров на `uma.moe`.
- **Модель гонки 12 бегунов (`Plackett–Luce`) и две метрики счёта**: точный расчёт финишных мест, срабатываний скиллов и командного `1-2-3 Sweep` без «фантомных» побед — отображаются **потенциал рекорда недели** и **средний ожидаемый счёт за билет**, а также точный `Support Bonus %` по уровням карт.
- **Экономика навыков (`TT / 100 SP`) и база ивентов GameTora**: встроенная база ивентовых навыков для 567 карт поддержки, корректная типизация хилов (`ability_type == 9`), надёжность условий трассы и всплывающее окно с разбором механики + игровым описанием.
- **Многопоточный асинхронный расчёт и глобальная оптимизация 15 слотов**: полный перебор комбинаций бегунов, стилей и 5 сценариев (*URA Finale*, *Unity Cup*, *Our Grand Concert*, *Trackblazer*, *Grand Masters*) в фоне с контрастным индикатором прогресса и ETA.
- **Наследие и аудит подписок (`Following`)**: выбор Наследия 1 из ваших ветеранов, сворачиваемый блок Наследия 2 (аренда) с `uma.moe`, генерация UQL-запроса и аудит подписок (*ключевые*, *полезные*, *дубликаты*, *устарели*).
- **Темы оформления и мультиязычность (`RU` / `EN`)**: тёмная и светлая темы, встроенные русская и английская локализации с переключением без перезапуска и автоподгрузка пользовательских переводов из `locales/<код>.json`.
- **Встроенный запуск `umadump.exe`**: снятие дампа данных прямо из памяти работающей игры в фоне (без всплывающей консоли) с автоматическим пересчётом состава.

---

## Быстрый старт

1. Скачайте актуальный **`UmaBest.exe`** со страницы [**Releases**](https://github.com/Sigvey/UmaBest/releases/latest) и поместите его в отдельную папку (например, `D:\UmaBest`).
2. Запустите `UmaBest.exe` — на новом устройстве автоматически откроется **мастер первичной настройки**:
   - **Шаг 1**: перейдите по ссылке на [**werseter/umadump**](https://github.com/werseter/umadump) и **перетащите `umadump.exe`** прямо в окно мастера (или выберите через проводник) — программа сама установит его в `umadump/`.
   - **Шаг 2** *(опционально)*: перейдите на [**uma.moe**](https://uma.moe/) и вставьте свой **API-ключ (`X-API-Key`)** для поиска перентов и доноров MLB-карт.
3. Запустите *Umamusume* и нажмите **«Сделать дамп»**. База `master.mdb` подхватывается из Steam автоматически, а весь кеш и конфиг сохраняются в `%LOCALAPPDATA%\UmaBest\`, чтобы рядом с `UmaBest.exe` оставалась только папка `umadump/`:

```text
UmaBest/
├── UmaBest.exe
└── umadump/
    ├── umadump.exe            # устанавливается перетаскиванием в мастер настройки
    ├── card_data.json         # создаётся при снятии дампа
    ├── support_card_data.json
    ├── trained_chara_data.json
    └── friend_data.json
```

---

### Добавление новых языков

Встроенные переводы находятся в [`locales/ru.json`](locales/ru.json) и [`locales/en.json`](locales/en.json). Чтобы добавить новый язык без перекомпиляции:

1. Скопируйте [`locales/en.json`](locales/en.json) в папку `locales/<код>.json` рядом с `UmaBest.exe` (или в `%LOCALAPPDATA%\UmaBest\locales\`).
2. Обновите блок `_meta` (`"code"`, `"name"`, `"short"`) и переведите ключи в `"strings"`.
3. Перезапустите `UmaBest.exe` — новый язык появится в переключателе автоматически.

---

## Сборка из исходников

Для сборки под Windows требуется установленный **Rust** (таргет `x86_64-pc-windows-gnullvm`) и **`LLVM-MinGW`** (`UCRT`):

```powershell
git clone https://github.com/Sigvey/UmaBest.git
cd UmaBest
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

Скрипт соберёт релизный бинарник без консольного окна (`#![windows_subsystem = "windows"]`) и скопирует его в `UmaBest.exe`.

---

## Благодарности и использованные проекты (Credits)

- [**umadump**](https://github.com/werseter/umadump) by [**@Werseter**](https://github.com/werseter) — инструмент для извлечения данных аккаунта *Umamusume* (`card_data.json`, `support_card_data.json`, `trained_chara_data.json`, `friend_data.json`) в формате JSON.
- [**uma.moe**](https://uma.moe/) — база и API для подбора Rental-перентов (`v3/search`) и поиска доноров MLB-карт поддержки.
- [**GameTora**](https://gametora.com/umamusume) — обложки карт поддержки, портреты персонажей и иконки скиллов.

---

## Лицензия

Проект распространяется под лицензией **MIT** — подробности в файле [`LICENSE`](LICENSE).

<sub>Неофициальный фанатский инструмент для *Umamusume: Pretty Derby*. Все игровые ресурсы и торговые марки принадлежат Cygames, Inc.</sub>
