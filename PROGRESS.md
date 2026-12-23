# Ratato • состояние

Быстрая сборка CLI. build ratato mac PASS с установкой и hello, build ratato win PASS (PE32+ x64, запуск на Windows не проверен), selftest PASS. При параллельных изменениях Rust verify не прошёл smoke и при повторе fmt.

Главный принцип — простота написания, большая польза. Инженерная цель — [самокомпиляция без Rust и LLVM](docs/SELF_HOSTING.md). Этапы 11–19 включают обязательные результаты ADR-019. Версии обозначают план.

Порядок сверху вниз. Статусы TODO, ACTIVE, BLOCKED, DONE. Последняя колонка хранит краткое свидетельство проверки.

| ID | Версия | Этап | Статус | Проверка |
|---|---|---|---|---|
| 00 | dev | Проверить поставку | DONE | python3 tools/rat.py verify PASS 7/7, cargo build --release -p rat PASS. Rust 1.100.1, минимум 1.70 не проверен |
| 01 | 0.0.1 | Фронтенд | DONE | python3 tools/rat.py test frontend PASS 6, python3 tools/rat.py verify PASS 7/7, release PASS. run ограничен Print. |
| 02 | 0.0.2 | Области видимости и числа | DONE | python3 tools/rat.py test types (5), test runtime (2), verify PASS 7/7, bench PASS, release offline PASS. Исполнение выражений ждёт VM. |
| 03 | 0.0.3 | Байткод и CLI | DONE | python3 tools/rat.py test vm PASS 3, verify PASS 7/7, release --locked offline PASS. Пока только прямые переходы вперёд. |
| 04 | 0.0.4 | Поток управления и функции | DONE | python3 tools/rat.py test vm PASS 6, verify PASS 7/7, release offline PASS. 11 примеров GUIDE проверены. for пока только с range. |
| 05 | 0.0.5 | Коллекции и строки | DONE | python3 tools/rat.py test collections PASS 4, verify PASS 7/7, release --locked offline PASS, 16 программ GUIDE. Поиск ключа линейный. |
| 06 | 0.0.6 | Классы и лямбды | DONE | python3 tools/rat.py test objects PASS 6, verify PASS 7/7, release offline PASS, 21 программа GUIDE. Циклические ссылки пока не собираются. |
| 07 | 0.0.7 | Модули, ошибки и тесты | DONE | python3 tools/rat.py test exceptions PASS 5, verify PASS 7/7, release offline PASS. target.rat run и test PASS 1. Импорт пока локальный. |
| 08 | 0.0.8 | Базовый сборщик | DONE | python3 tools/rat.py test gc_ PASS 8, verify PASS 7/7, release offline PASS. В обоих режимах освобождено 3612 из 3612. Порог по слотам, сборка синхронная. |
| 09 | 0.0.9 | Стандартная библиотека | DONE | python3 tools/rat.py test stdlib PASS 4, python3 tools/rat.py smoke PASS, python3 tools/rat.py verify PASS 7/7 (50 Rust, 29 программ GUIDE), python3 tools/rat.py exec cargo build --locked --offline --release -p rat PASS. Реальный отказ записи macOS проверен. ADR-017. |
| 10 | 0.1.0 | Alpha и REPL | DONE | python3 tools/rat.py test repl:: PASS 2, python3 tools/rat.py smoke PASS, python3 tools/rat.py verify PASS 7/7 (52 Rust, 29 программ GUIDE), python3 tools/rat.py exec cargo build --locked --offline --release -p rat PASS. CLI, временный проект, откат REPL и TTY проверены. ADR-018. |
| 11 | 0.2.0 | Собственный AOT | DONE | macOS arm64. python3 tools/rat.py test aot_ PASS 3, verify PASS 8/8 (55 Rust, 30 программ GUIDE, VM без AOT). RAT_AOT_PROFILE=release/size/fast по очереди с python3 tests/smoke.py и debug в verify — по 128 сравнений VM/AOT. Standalone PASS. cargo build --locked --offline --release -p rat PASS. ABI и ограничения в ADR-020. |
| 12 | 0.3.0 | Лексер и парсер | DONE | Лексер и парсер на Ratato, read, else if, async, await, parallel и отмена. python3 tools/rat.py test frontend PASS 10, python3 tools/rat.py test tasks_ PASS 6, python3 tools/rat.py verify PASS 8/8 (65 Rust, 39 GUIDE, 152 сравнения VM/AOT). cargo build --locked --offline --release -p rat PASS. examples/neuron.rat fast AOT с --threads=1 и 3 PASS. ADR-021–024. |
| 13 | 0.4.0 | Анализ имён и построение MIR | DONE | Имена, классы, типы и MIR на Ratato. Фигурные скобки и короткая запись. Локальные пакеты, SHA-256, кеш, lock и отдельный мост PyO3. python3 tools/rat.py test semantic PASS 6, test frontend PASS 11, test stdlib PASS 4. python3 tools/rat.py verify PASS 9/9 (72 Rust, 40 GUIDE, 160 сравнений VM/AOT и tests/integration.py). python3 tools/rat.py exec python3 tests/integration.py --python PASS с CPython 3.12. cargo build --release --locked --offline -p rat PASS. VSIX 0.4.1, node editors/vscodium/test.js PASS. ADR-025–029. |
| 14 | 0.5.0 | Компилятор на Ratato | ACTIVE | python3 tools/rat.py test aot PASS 9. Ratato готовит вызовы из MIR, генерирует ARM64, Mach-O и план сборки. Четыре профиля, два поколения и отдельная программа. См. ADR-031, ADR-033, ADR-035 |
| 15 | 0.6.0 | Среда исполнения и GC | ACTIVE | python3 tools/rat.py test gc PASS 11, python3 tools/rat.py test vm PASS 14. На Ratato работают планирование страниц, управление стеком и цикл VM, GC, выбор обработчика, заполнение массивов и сортировка строк. Хранение значений, примитивы и загрузочная VM остаются в Rust. ADR-037–041 |
| 16 | 0.7.0 | Первая самокомпиляция | TODO | — |
| 17 | 0.8.0 | Независимая сборка | TODO | — |
| 18 | 0.9.0 | Воспроизводимость сборки | TODO | — |
| 19 | 1.0.0 | Независимый релиз | TODO | — |

Расширение VSCodium 0.2.0 вне плана этапов. node editors/vscodium/test.js PASS, установка VSIX и дополнение m. в отдельном профиле PASS, python3 tools/rat.py verify PASS 8/8. Цвета тем вручную не проверены.

VSCodium 0.2.1 установлен. Запуск ⌘ Enter на копии control.rat с пробелом в пути в тестовом профиле через ratato.run вернул 0. node editors/vscodium/test.js PASS.

Пакет VSCodium 0.2.2 собран локально. node editors/vscodium/test.js PASS. Передача диалога в терминал проверена на имитации API, установка и запуск 0.2.2 в редакторе не проверены.

VSCodium 0.4.3 — семь шаблонов списков arr/list. Установка подтверждена CLI. node editors/vscodium/test.js PASS, python3 tools/rat.py test PASS (73), arrfull вывел 10, 2, 3, 4. Переходы Tab в живом окне не проверены.

Этап 14, macOS arm64. python3 tools/rat.py verify PASS 9/9, 73 теста Rust, 42 программы GUIDE, VM/AOT debug 164, stage1 stage2, integration без Python и Clippy. python3 tools/rat.py exec cargo build --locked --offline --release -p rat PASS. node editors/vscodium/test.js PASS. Для read без скобок и println добавлены examples/ask.rat и регрессии в tests/smoke.py. Сборка без AOT теперь также проверяет MIR встроенных проходов. Суффикс .app у отдельного файла на этой машине приводил к SIGKILL, поэтому тест запускает обычный исполняемый файл. Временная копия build.rat с изменённой диагностикой пересобрана через target/release/ratc, новый текст подтверждён без Cargo. Ввод в окне VSCodium вручную не проверен.

VSCodium 0.4.4 установлен. node editors/vscodium/test.js target/release/rat PASS, 50 сортировок в двух направлениях, 10 проверок E201 для [], пять исходных примеров PASS. Tab в интерфейсе не проверен.

Цикл for со счётчиком и .Lentgh — ADR-032. python3 tools/rat.py verify PASS 9/9, 171 сравнение VM/AOT. Release и нативный пример PASS. Шаг ограничен формой i++.

Этап 14, ADR-033. python3 tools/rat.py test aot PASS 7, python3 tools/rat.py verify PASS 9/9 после исправления лексера для i++, 76 тестов Rust, 44 программы GUIDE, VM/AOT debug 171, два поколения компилятора. python3 tools/rat.py exec cargo build --locked --offline --release -p rat PASS. Проверены пересборка из target/release/ratc-macho без Cargo, путь с пробелом и кириллицей, повреждённый шаг сборки и неверный размер заголовка во временной копии. При ошибках нет результата и временных каталогов.

VSCodium 0.4.5 установлен. node editors/vscodium/test.js target/release/rat PASS. Раздел contributes установленного пакета проверен. Нажатие ⌘⌥J в окне не проверено.

ADR-034. print без переноса, println с переносом. python3 tools/rat.py verify PASS 9/9, 77 тестов Rust. Старым программам для прежнего вывода нужен println.

Этап 14, ADR-035. python3 tools/rat.py test aot PASS 9, python3 tools/rat.py verify PASS 9/9. 78 тестов Rust, 45 примеров GUIDE, VM/AOT debug 173, stage1 stage2, integration без Python и Clippy. python3 tools/rat.py exec cargo build --locked --offline --release -p rat PASS. Цепочка release → fast → size собрала examples/ask.rat. При изменении только таблицы вызовов в копии prepare.rat и пересборке через нативный компилятор без Cargo результат изменился с «42» с переводом строки на «42» без него. Исходники проекта в этом опыте не менялись.

Этап 14 ACTIVE, ADR-036. Экспорт csharp и dotnet. python3 tools/rat.py test csharp PASS 2, RAT_TEST_DOTNET=1 python3 tools/rat.py verify PASS 9/9, 80 тестов Rust. На SDK 11 проверены обе ветки examples/start.rat, функция с while и проект rat new. Release --locked --offline PASS. Остаются неполное покрытие языка, восстановление имён и различия обработки ввода.

Этап 15. python3 tools/rat.py verify PASS 9/9, 81 тест Rust, два поколения компилятора, VM/AOT, integration без Python и Clippy. python3 tools/rat.py test gc PASS 11, включая сравнение на 16 графах, цепочку из 20 001 узла и 1 500 освобождений при трёх слотах. python3 tools/rat.py exec cargo build --locked --offline --release -p rat PASS. Проверены автономная справка при пустом PATH, совпадение rat docs с GUIDE.md, пять сортировок в VM и нативном fast. Минимальный пример println [].sort() теперь возвращает [], регрессия в tests/smoke.py. Сборка без Rust и публикация альфы не выполнялись.

Сортировки и экспорт C#, ADR-041. E701 `<sort>:45` возникал у установленной команды rat с лямбда-версией runtime/sort.rat. python3 tools/rat.py test csharp PASS 6, RAT_TEST_DOTNET=1 python3 tools/rat.py verify PASS 9/9, 87 тестов Rust, 51 программа GUIDE, VM/AOT debug 186, integration без Python и Clippy. В .NET 11 вывод examples/sort_all.rat и examples/sort.rat совпадает с Ratato, examples/arrays.rat совпадает по длине, границам и порядку, 23 программы руководства совпадают построчно. build ratato mac PASS с установкой, резервная копия ~/.local/bin/rat-backup-9n61ei1d. node editors/vscodium/test.js PASS. В C# не переносятся словари, классы, строки, задачи, switch, try и импорты std. Случайные числа .NET отличаются от Ratato.

Сайт руководства, установщик и импорт на GitHub, ADR-042. Репозиторий ratato-rust/ratato-lang, сборки и сайт собирает python3 tools/rat.py release в dist/. Пользователь выложил пре-релиз 0.4 из сборок commit 7d0e1df, SHA256SUMS добавлен в релиз после сверки хешей с опубликованными архивами. Сайт опубликован на https://ratato-rust.github.io/ratato-lang/: HTTP 200, 53 примера, 24 ссылки на файлы репозитория переписаны в адреса GitHub. Настоящая установка curl -fsSL https://raw.githubusercontent.com/ratato-rust/ratato-lang/main/install.sh | sh в изолированном HOME PASS: найден пре-релиз 0.4 без стабильного релиза, сумма сошлась, сайт скачан со страниц GitHub. RAT_TEST_DOTNET=1 python3 tools/rat.py verify PASS 9/9, 96 тестов Rust, 186 сравнение VM/AOT, integration без Python, installer, Clippy. build ratato mac PASS с установкой, резервная копия ~/.local/bin/rat-backup-at5wjdxq. Сайт проверен в Chrome: ширина 390 и 1440, обе темы, якоря, поиск, копирование. Не проверено: install.ps1 не запускался, rat.exe не запускался на Windows, Linux-сборки нет, корневой SHA256SUMS устарел.
