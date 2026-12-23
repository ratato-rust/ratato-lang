# Передача работы

Сайт руководства, установщик и импорт на GitHub готовы по запросу пользователя, ADR-042. Репозиторий github.com/ratato-rust/ratato-lang, формат объектов SHA-256: локальный git init делайте с --object-format=sha256, push — через credential.helper=!gh auth git-credential. actions/checkout в таком репозитории не работает, поэтому workflow сайта клонирует ветку по имени. Сайт опубликован: https://ratato-rust.github.io/ratato-lang/, его пересобирает .github/workflows/pages.yml при каждом push в main на ubuntu-latest, от push до публикации около минуты. macOS-раннер не брать: у GitHub их не хватает, задание снимается через 15 минут ожидания. Другой раннер задаётся входом runner при запуске workflow_dispatch. Для повтора выполните rat docs — откроется сайт; rat docs --text печатает текст; rat docs --site перезаписывает страницу в папке данных, страница той же версии сама не обновляется. Сборки для релиза: python3 tools/rat.py release, файлы в dist/, в релизе нужны rat-<система>-<архитектура>.tar.gz и SHA256SUMS. Пре-релиз 0.4 выложил пользователь из сборок commit 7d0e1df, SHA256SUMS туда добавлен, настоящая установка curl | sh проверена в изолированном HOME. Установщик берёт последний стабильный релиз, а если его нет — последний из списка, включая альфы; явный тег ищется как написан и с v. В shell-скриптах пишите ${VAR} перед не-ASCII символом: bash 3.2 на macOS иначе читает первый байт «» в имя переменной и падает с unbound variable. Установленная команда rat обновлена, прежняя в ~/.local/bin/rat-backup-at5wjdxq. Осталось: install.ps1 не запускался, Linux-сборок нет, корневой SHA256SUMS — устаревший манифест комплекта. Адрес репозитория в install.sh, install.ps1 и руководстве — ratato-rust/ratato-lang.

Сортировка и экспорт C# завершены по запросу пользователя, ADR-041. E701 `<sort>:45` возникал только у установленной команды rat с лямбда-версией runtime/sort.rat. Для повтора выполните rat compile dotnet examples/sort_all.rat -o SortAllApp и dotnet run --project SortAllApp, ожидается пять строк [1, 2, 2, 5, 7]. Если E701 вернётся, выполните build ratato mac и повторите. В C# не переносятся словари, классы, строки, задачи, switch, try и импорты std. В руководстве удалены повторы раздела массивов и восстановлены заголовки «Сортировка списков в VSCodium» и «Сортировка в C#». Резервная копия прежней команды в ~/.local/bin/rat-backup-9n61ei1d.

Проверить build ratato win и build ratato mac. В ~/.local/bin/build задан временный Rust из строки ниже и локальный LLVM-MinGW в .ratato/mingw/bin. Предыдущая установка в ~/.local/bin/rat-backup-3swvlonr. Для Windows осталось запустить rat.exe run tests/hello.rat на Windows x64.

Текущая задача — этап 15 ACTIVE по запросу пользователя. python3 tools/rat.py next показывает 14 из-за незавершённых инструментов. Читай prompts/15.md, skills/runtime/SKILL.md и ADR-037–041. Проверь rat docs array и rat run examples/arrays.rat. Ожидается список из 30 чисел и 20 пар в порядке первого числа. Минимальный пример — a[,] = [$size:2], затем с новой строки println a.random(1,1).(-2,-2).sort(). Ожидается [[1, -2], [1, -2]].

runtime/memory.rat планирует страницы, runtime/vm.rat ведёт стек управления, crates/rat/src/vm/machine.rs связывает его с хостом. Риск — два представления стека при раскрутке исключений. Следующий шаг — выделить хранилище регистров и физическую память за минимальным интерфейсом, убрать дублирование кадров и проверить без загрузочной VM Rust. Для GC пока нужен снимок графа. Предыдущая резервная копия в ~/.local/bin/rat-backup-nlr3f5c5.

Этап 14 ACTIVE, версия CLI 0.4.0. Выполни python3 tools/rat.py next. Подготовка вызовов из MIR, генератор ARM64, объект Mach-O и порядок сборки перенесены в compiler/prepare.rat, compiler/arm64.rat, compiler/macho.rat и compiler/build.rat. На macOS arm64 собери target/release/ratc-mir --compiler compiler -o target/release/ratc2, затем target/release/ratc2 examples/ask.rat -o target/release/ask. Выбирай свободные имена. Рядом с ratc нужна librat.a. См. ADR-030–035, docs/SELF_HOSTING.md, prompts/14.md, skills/tooling/SKILL.md. В Rust остаются хост сборки, адаптер таблиц проверенного MIR, запись блоков, запуск ld и runtime. Эталоны aot/reference.rs и aot/object.rs входят только в тесты. Остались задачи инструментов из карточки 14, в том числе LSP, форматтер, линтер, explain, fix и редакторы. Для независимости от Rust нужен этап 15.

Главный принцип — простота написания, большая польза. Используй фигурные скобки, короткие print и read, команды без обязательной main. Пример target/release/rat run examples/start.rat принимает Маша и 5 на отдельных строках. Ответ «Верно!». См. ADR-025–029 и docs/GUIDE.md.

Проверено в 0.4.0 на macOS arm64. verify PASS 9/9, 72 Rust, 40 программ GUIDE, 160 сравнений VM/AOT и tests/integration.py. test stdlib PASS 4, release --locked --offline PASS, запуск hello с пустым PATH PASS. В dev для rat включена оптимизация уровня 1 после таймаута compiler/selftest.rat. При повторном замере самопроверка заняла 2,4 с, лимит 10 с сохранён. Старый кеш Cargo содержал неполные исходники, используй обновлённую строку окружения ниже.

Пакеты — crates/rat/src/packages.rs и tests/index. Проверены установка, удаление, повтор из кеша, конфликт версий, повреждение архива и сохранность lock. Один модуль на несжатый ZIP. Индекс должен быть доверенным. Мост PyO3 имеет отдельные Cargo.toml и Cargo.lock. Профиль tests/integration.py --python и Clippy моста прошли. Для повтора после сборки основного CLI из корня:

    export RAT_PYTHON=/opt/homebrew/bin/python3.12 RAT_PYTHON_BRIDGE="$PWD/crates/python/target/debug/libratato_python.dylib"
    PYO3_PYTHON="$RAT_PYTHON" cargo build --locked --offline --manifest-path crates/python/Cargo.toml
    python3 tools/rat.py exec python3 tests/integration.py --python

Риск — цена отдельного запуска CPython для каждого вызова python.math. Для обычных вычислений доступен std.math. Подключать Python к базовой сборке не нужно.

Адаптеры в crates/rat/src/semantic. Прежние resolver.rs, classes.rs, types.rs и mir.rs нужны для первой сборки встроенных проходов и эталонных тестов. Риск — затраты времени и памяти на таблицы и поиск специализаций. Для отладочного запуска compiler/semantic_test.rat, который теперь импортирует три прохода, отдельный таймаут smoke равен 30 секундам. Обычным программам оставлен прежний лимит.

Задачи в crates/rat/src/vm/jobs.rs. Временные зависимости Tokio и Rayon. async-функция занимает поток до завершения, лимит 256. Копирование графов и запуск задач на маленьких списках могут обходиться дороже обычного map. Ограничения глубины — 32 для задач и 64 при копировании. Отмена кооперативная. Rust 1.85+ по манифесту, нижняя граница отдельно не проверена.

Сохрани пользовательские examples/hello.rat, examples/memory.rat и examples/target.rat. У hello несколько значений в return (E011), у target фильтр возвращает int (E201). Обе ошибки воспроизведены и на 0.2.0. Рабочие эталоны лежат в tests. Обновляй docs/GUIDE.md. Rust и кеш Cargo временные.

    export CARGO_HOME="/var/folders/hs/wc71m2056n7cq579hjvfk6qw0000gn/T/tmp.XjX4E58p6n/cargo13" RUSTUP_HOME="/var/folders/hs/wc71m2056n7cq579hjvfk6qw0000gn/T/tmp.XjX4E58p6n/rustup" PATH="/var/folders/hs/wc71m2056n7cq579hjvfk6qw0000gn/T/tmp.XjX4E58p6n/cargo/bin:$PATH"

Расширение вне этапа 12 находится в editors/vscodium. Начни с node editors/vscodium/test.js. Установка описана в конце GUIDE. В отдельном профиле VSCodium после активации проверено дополнение m. для import std.math as m. Первый запрос может опередить активацию. Подсказки пока не учитывают области видимости и типы.

В настройках VSCodium ratato.executable указывает на /Volumes/Files/Ratato/target/release/rat. В ~/.local/bin обновлены rat и librat.a из release. Старая команда сохранена в ~/.local/bin/rat-backup-s3tn4s7b/rat. После очистки target потребуется пересборка.

Проверь examples/ask.rat через ⌘ Enter в живом окне после перезагрузки. Расширение открывает терминал при read и импортах. Проверены шаблон println и выбор терминала тестами JS, проверен реальный ввод через PTY для examples/start.rat.

VSCodium 0.4.3 установлен. В пустом .rat наберите arrfull, Ctrl+Пробел, выберите шаблон и смените numbers через первое поле. Проверьте Tab в редакторе. node editors/vscodium/test.js и запуск примера через target/release/rat прошли.

Итог этапа 14 на текущем шаге. python3 tools/rat.py verify PASS 9/9, 73 теста Rust, 42 примера GUIDE, 164 сравнения VM/AOT, stage1 stage2. Release и target/release/ratc собраны. Изменение текста ошибки в копии build.rat проверено через пересборку нативным ratc без Cargo. Дальнейшие изменения Mach-O описаны в ADR-033.

VSCodium 0.4.4 установлен. Для повтора выполните node editors/vscodium/test.js target/release/rat. В пустом .rat наберите arrsortinsertion, Ctrl+Пробел, выберите шаблон. Осталось проверить Tab в окне редактора и заменить > на <. Ожидается [5, 4, 2, 2, 1].

ADR-032. Для проверки выполните python3 tools/rat.py test guide. Пример for i = 0, i < 3, i++ { print i } выводит 0, 1, 2. verify PASS 9/9. target/release/rat обновлён. При оптимизации временного списка сохраните шаг после continue и повторное вычисление условия.

ADR-033. verify PASS 9/9, 76 тестов Rust, 44 программы GUIDE, 171 сравнение VM/AOT. Для проверки запусти target/release/ratc-macho examples/ask.rat -o target/release/ask и введи имя при запуске target/release/ask. Используй свободное имя. Старый target/release/ratc использует прежний протокол, нужен новый ratc-macho и совместимая librat.a. Обновлены ~/.local/bin/rat и librat.a, копия предыдущей пары в ~/.local/bin/rat-backup-hhsn184p. Подготовку из MIR см. в ADR-035.

VSCodium 0.4.5 на Mac. В .rat наберите arrsort и нажмите ⌘⌥J. Проверить появление пяти шаблонов в живом окне.

ADR-034. Запусти rat run tests/output.rat | od -c. Ожидается a1b, два переноса и c без переноса. verify PASS 9/9. Обновлены target/release и ~/.local/bin/rat с librat.a, резервная копия ~/.local/bin/rat-backup-NBJKysw2.

ADR-035. Проверено на macOS arm64, verify PASS 9/9, 78 тестов Rust, 45 программ GUIDE, 173 сравнения VM/AOT. Для повтора выполните target/release/ratc-mir examples/ask.rat -o target/release/ask-mir и запустите target/release/ask-mir. Нужны свободное имя выходного файла и совместимая librat.a. Предыдущий ratc-macho использует старый формат входа. Для этапа 15 остаются хост, адаптер проверенного MIR, VM, управление памятью и библиотека исполнения на Rust.

ADR-036. Проверьте rat compile dotnet examples/start.rat -o StartApp и dotnet run --project StartApp в свободном каталоге. Введите Маша и 5. Ожидается «Верно!». Поддерживается часть HIR, пока без списков и for. Резервная копия rat и librat.a перед обновлением ~/.local/bin находится в ~/.local/bin/rat-backup-CeBdbtCi.

Этап 15. verify PASS 9/9, test gc PASS 11, release PASS. Продолжить отделение физической памяти и стека от Rust. Сортировка встроена через modules.rs, при наличии пользовательского метода sort он имеет приоритет во всей программе. Для устранения ограничения перенести выбор метода на этап проверки типа получателя.
