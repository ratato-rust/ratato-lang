#!/bin/sh
# Установщик Ratato: программа из GitHub Releases и сайт руководства из GitHub Pages.
#
#   sh install.sh
#   curl -fsSL https://raw.githubusercontent.com/ratato-rust/ratato-lang/main/install.sh | sh
#
# Настройки через переменные окружения:
#   RATATO_REPO       репозиторий GitHub, по умолчанию ratato-rust/ratato-lang
#   RATATO_VERSION    тег релиза, например 0.4 или v0.4.0. По умолчанию последний
#                     стабильный релиз, а если его нет — последний, включая альфы.
#   RATATO_PREFIX     каталог программы, по умолчанию ~/.local/bin
#
# Коды возврата: 0 — успех, 1 — скачивание, 2 — неподдерживаемая система,
# 3 — повреждённый архив или контрольная сумма, 4 — не удалось записать файлы.
set -eu

REPO="${RATATO_REPO:-ratato-rust/ratato-lang}"
VERSION="${RATATO_VERSION:-latest}"
PREFIX="${RATATO_PREFIX:-${HOME:-}/.local/bin}"
RELEASES="${RATATO_RELEASES_URL:-https://github.com/$REPO/releases}"
OWNER="${REPO%%/*}"
DOCS="${RATATO_DOCS_URL:-https://$OWNER.github.io/${REPO#*/}/index.html}"
SOURCE="https://github.com/$REPO#быстрая-сборка-ratato"

fail() {
    printf 'ratato: %s\n' "$2" >&2
    exit "$1"
}

[ -n "${HOME:-}" ] || fail 4 "Не найден домашний каталог. Задайте HOME или RATATO_PREFIX."

# 1. Система и имя готовой сборки.
system="$(uname -s)"
machine="$(uname -m)"
case "$system" in
    Darwin) os="macos" ;;
    Linux) os="linux" ;;
    *) fail 2 "Готовой сборки для $system нет. Соберите Ratato из исходников: $SOURCE" ;;
esac
case "$machine" in
    arm64 | aarch64) arch="arm64" ;;
    x86_64 | amd64) arch="x86_64" ;;
    *) fail 2 "Готовой сборки для процессора $machine нет. Соберите Ratato из исходников: $SOURCE" ;;
esac
asset="rat-$os-$arch.tar.gz"

# 2. Инструменты.
command -v tar >/dev/null 2>&1 || fail 4 "Не найдена программа tar."
LIST="${RATATO_LIST_URL:-https://api.github.com/repos/$REPO/releases?per_page=1}"
if command -v curl >/dev/null 2>&1; then
    fetch() { curl -fsSL "$1" -o "$2"; }
    fetch_text() { curl -fsSL "$1"; }
elif command -v wget >/dev/null 2>&1; then
    fetch() { wget -q "$1" -O "$2"; }
    fetch_text() { wget -q -O - "$1"; }
else
    fail 4 "Нужна программа curl или wget."
fi
if command -v sha256sum >/dev/null 2>&1; then
    sum() { sha256sum "$1" | cut -d ' ' -f 1; }
elif command -v shasum >/dev/null 2>&1; then
    sum() { shasum -a 256 "$1" | cut -d ' ' -f 1; }
else
    fail 4 "Нужна программа sha256sum или shasum."
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/ratato-install.XXXXXX")"
trap 'rm -rf "$work"' EXIT
trap 'exit 130' INT TERM
chmod 700 "$work"

# 3. Адрес релиза. По умолчанию берётся последний стабильный релиз. Если его нет,
#    последний из списка, включая альфы. Явный тег ищется как написан и с v в начале.
if [ "$VERSION" = latest ] && fetch "$RELEASES/latest/download/SHA256SUMS" "$work/SHA256SUMS" 2>/dev/null; then
    base="$RELEASES/latest/download"
else
    tag="$VERSION"
    if [ "$tag" = latest ]; then
        tag="$(fetch_text "$LIST" 2>/dev/null | grep -m1 '"tag_name"' | cut -d '"' -f 4)"
    fi
    base=""
    if [ -n "$tag" ]; then
        for candidate in "$tag" "v$tag"; do
            if fetch "$RELEASES/download/$candidate/SHA256SUMS" "$work/SHA256SUMS" 2>/dev/null; then
                base="$RELEASES/download/$candidate"
                VERSION="$candidate"
                break
            fi
        done
    fi
    # Фигурные скобки обязательны: иначе bash 3.2 на macOS читает имя переменной вместе с «».
    [ -n "$base" ] ||
        fail 1 "Не удалось найти релиз для версии «${VERSION}». Проверьте тег и доступ к сети или укажите тег через RATATO_VERSION."
fi

printf 'Скачиваю Ratato %s для %s-%s\n' "$VERSION" "$os" "$arch"
fetch "$base/$asset" "$work/$asset" ||
    fail 1 "Готовой сборки $asset в релизе $VERSION нет. Соберите Ratato из исходников: $SOURCE"

# 4. Контрольная сумма защищает от повреждённой загрузки. Суммы приходят из того же релиза.
expected="$(grep " $asset\$" "$work/SHA256SUMS" | cut -d ' ' -f 1 | head -n 1)"
[ -n "$expected" ] || fail 3 "В SHA256SUMS нет строки для $asset. Релиз собран неправильно."
actual="$(sum "$work/$asset")"
[ "$expected" = "$actual" ] ||
    fail 3 "Контрольная сумма $asset не совпала: ожидалась $expected, получена $actual. Файл не установлен."

# 5. Распаковка и проверка, что внутри действительно программа.
mkdir "$work/unpack"
tar -xzf "$work/$asset" -C "$work/unpack" || fail 3 "Архив $asset не распаковывается."
[ -f "$work/unpack/rat" ] || fail 3 "В архиве $asset нет файла rat."
chmod 755 "$work/unpack/rat"

# 6. Установка в каталог пользователя, без прав администратора.
mkdir -p "$PREFIX" || fail 4 "Не удалось создать каталог $PREFIX. Укажите другой через RATATO_PREFIX."
[ -w "$PREFIX" ] || fail 4 "Каталог $PREFIX закрыт для записи. Укажите другой через RATATO_PREFIX."
if [ -e "$PREFIX/rat" ] || [ -e "$PREFIX/librat.a" ]; then
    stamp="$(date +%Y%m%d-%H%M%S)"
    backup="$PREFIX/rat-backup-$stamp"
    number=1
    # Две установки в одну секунду не должны спорить об одном каталоге.
    while [ -e "$backup" ]; do
        backup="$PREFIX/rat-backup-$stamp-$number"
        number=$((number + 1))
    done
    mkdir "$backup"
    for file in rat librat.a; do
        if [ -e "$PREFIX/$file" ]; then
            mv "$PREFIX/$file" "$backup/$file"
        fi
    done
    printf 'Прежняя версия сохранена в %s\n' "$backup"
fi
for file in rat librat.a; do
    if [ -f "$work/unpack/$file" ]; then
        cp "$work/unpack/$file" "$PREFIX/$file" || fail 4 "Не удалось записать $PREFIX/$file."
    fi
done
"$PREFIX/rat" --version >/dev/null 2>&1 ||
    fail 4 "Программа $PREFIX/rat не запускается. Прежняя версия лежит рядом в rat-backup-*."

# 7. Сайт руководства: сначала из встроенного текста, затем свежая копия из GitHub Pages.
#    Скачанный файл заменяет собранный, только если это действительно сайт Ratato.
page=""
if page="$("$PREFIX/rat" docs --site 2>/dev/null)"; then
    if fetch "$DOCS" "$work/index.html" 2>/dev/null && grep -q 'name="generator" content="rat ' "$work/index.html"; then
        if cp "$work/index.html" "$page.new" && mv "$page.new" "$page"; then
            printf 'Сайт руководства скачан из %s\n' "$DOCS"
        else
            printf 'Сайт руководства собран из встроенного текста: не удалось заменить %s\n' "$page"
        fi
    else
        printf 'Сайт руководства собран из встроенного текста: %s недоступен\n' "$DOCS"
    fi
else
    printf 'ratato: сайт руководства не записан. Команда rat docs соберёт его при первом запуске.\n' >&2
fi

# 8. Что делать дальше.
printf '\nУстановлено: %s\n' "$("$PREFIX/rat" --version)"
printf 'Каталог: %s\n' "$PREFIX"
[ -n "$page" ] && printf 'Сайт руководства: %s\n' "$page"
case ":$PATH:" in
    *":$PREFIX:"*) ;;
    *)
        printf '\nКаталог %s нет в PATH. Добавьте строку в файл запуска оболочки:\n  export PATH="%s:$PATH"\n' "$PREFIX" "$PREFIX"
        ;;
esac
printf '\nПервая программа:\n  rat new Привет\n  rat run Привет\nДокументация:\n  rat docs\n'
