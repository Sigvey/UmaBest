<div align="center">

# UmaBest

**Десктоп-приложение на Rust для подбора оптимальной команды Team Trials в *Umamusume: Pretty Derby* по реальным данным вашего аккаунта**

[![Release](https://img.shields.io/github/v/release/Sigvey/UmaBest?color=10b981&label=Release)](https://github.com/Sigvey/UmaBest/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-Desktop%20GUI-f59e0b?logo=rust)](Cargo.toml)
[![Platform](https://img.shields.io/badge/Platform-Windows%20x64-0ea5e9)](#быстрый-старт)
[![License](https://img.shields.io/github/license/Sigvey/UmaBest?color=64748b)](LICENSE)

</div>

UmaBest анализирует данные вашего аккаунта (*персонажей, карты поддержки, ветеранов, список друзей `Following`*) и базу `master.mdb` из Steam-версии игры, формируя оптимальный состав из **15 бегунов** для **Team Trials** — с готовыми билдами, колодами, скиллами и подбором перентов через `uma.moe`.

> [!NOTE]
> Утилита [`umadump.exe`](https://github.com/werseter/umadump) не включена в состав репозитория и релиза — скачайте её отдельно из [оригинального репозитория werseter/umadump](https://github.com/werseter/umadump) и поместите в папку `umadump/` рядом с `UmaBest.exe`.

---

## Основные возможности

- **Оптимизация 15 слотов Team Trials**: подбор по 3 бегуна на каждую дистанцию (`Sprint`, `Mile`, `Medium`, `Long`, `Dirt`) с учётом уникальности 15 персонажей, разнообразия стилей бега, ACE-бонуса `+10%` и калиброванной модели TT-очков.
- **Учёт 5 сценариев тренировки**: *URA Finale*, *Unity Cup*, *Our Grand Concert*, *Trackblazer*, *Grand Masters* — автоматический выбор лучшего сценария для каждой мусумы, фирменные цветные бейджи и подробная таблица сравнения внутри карточки билда.
- **Колода поддержки `2×3` с обложками**: 5 лучших карт аккаунта + 1 Borrow MLB Lv50 с учётом сценарных бонусов, ключевых скиллов и поиском доноров на `uma.moe`.
- **Рекомендуемые скиллы в цветах игры**: белые, золотые, розовые (эволюции) и радужные (ульты) скиллы с иконками и выезжающей панелью подробностей (разбор механики + описание из игры).
- **Перенты и аудит друзей (`Following`)**: выбор Локального Перента 1 из ваших ветеранов, сворачиваемый блок Перента 2 (Rental) с `uma.moe`, генерация UQL-запроса и аудит подписок (*ключевые*, *полезные*, *дубликаты*, *не актуальны*).
- **Встроенный запуск `umadump.exe`**: снятие дампа данных прямо из памяти работающей игры в фоне (без всплывающей консоли) с автоматическим пересчётом команды.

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
