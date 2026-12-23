// Тема, поиск, копирование и подсветка текущего раздела.
// Без этого файла руководство остаётся полностью читаемым.
(function () {
  'use strict';
  var root = document.documentElement;
  var byId = function (id) { return document.getElementById(id); };

  // Тема
  byId('theme').addEventListener('click', function () {
    root.dataset.theme = root.dataset.theme === 'dark' ? 'light' : 'dark';
    try { localStorage.setItem('ratato-theme', root.dataset.theme); } catch (e) {}
  });

  // Меню на узком экране сворачивается после выбора раздела
  var menu = document.querySelector('.menu');
  if (menu) menu.addEventListener('click', function (e) {
    if (e.target.closest('a')) menu.removeAttribute('open');
  });

  // Копирование кода примера
  document.addEventListener('click', function (e) {
    var button = e.target.closest('.copy');
    if (!button) return;
    var text = button.closest('.pane').querySelector('pre').innerText;
    var done = function () {
      button.textContent = 'Скопировано';
      setTimeout(function () { button.textContent = 'Копировать'; }, 1500);
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, function () { fallback(); });
    } else {
      fallback();
    }
    function fallback() {
      var range = document.createRange();
      var area = button.closest('.pane').querySelector('pre');
      range.selectNodeContents(area);
      var selection = getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      try { document.execCommand('copy'); } catch (err) {}
      selection.removeAllRanges();
      done();
    }
  });

  // Текст раздела без вложенных разделов: так поиск не дублирует главу для каждой темы
  var own = function (section) {
    return Array.from(section.childNodes)
      .filter(function (node) { return node.nodeType === 1 && node.nodeName !== 'SECTION'; })
      .map(function (node) { return node.innerText; })
      .join(' ');
  };
  var sections = Array.from(document.querySelectorAll('article section'));
  var index = sections.map(function (section) {
    var heading = section.querySelector('h2, h3');
    var title = heading.textContent.replace(/#$/, '');
    var text = own(section);
    return { id: heading.id, title: title, text: text, lower: text.toLowerCase() };
  });

  // Поиск
  var input = byId('search');
  var results = byId('results');
  var links = Array.from(document.querySelectorAll('aside a'));
  var current = -1;

  function hide() {
    results.hidden = true;
    results.innerHTML = '';
    current = -1;
  }

  function show(query) {
    var needle = query.trim().toLowerCase();
    if (!needle) { hide(); return; }
    var found = [];
    index.forEach(function (item, order) {
      var title = item.title.toLowerCase().indexOf(needle);
      var at = item.lower.indexOf(needle);
      if (title < 0 && at < 0) return;
      var rank = title === 0 ? 0 : title < 0 ? 2 : 1;
      found.push({ item: item, rank: rank, order: order, at: at < 0 ? 0 : Math.max(0, at - 40) });
    });
    found.sort(function (a, b) { return a.rank - b.rank || a.order - b.order; });
    results.innerHTML = '';
    if (!found.length) {
      results.innerHTML = '<p class="empty">Ничего не найдено. Попробуйте другое слово, например sort или список.</p>';
    }
    found.slice(0, 12).forEach(function (match) {
      var a = document.createElement('a');
      a.href = '#' + match.item.id;
      var text = match.item.text.replace(/\s+/g, ' ');
    var from = match.at;
    while (from > 0 && match.at - from < 40 && text[from - 1] !== ' ') { from--; }
    text = text.slice(from, match.at + 110).trim();
      a.innerHTML = '<b></b><small></small>';
      a.firstChild.textContent = match.item.title;
      a.lastChild.textContent = text;
      results.appendChild(a);
    });
    results.hidden = false;
    current = -1;
  }

  function move(step) {
    var items = results.querySelectorAll('a');
    if (!items.length) return;
    current = (current + step + items.length) % items.length;
    items.forEach(function (a, n) { a.classList.toggle('active', n === current); });
    items[current].scrollIntoView({ block: 'nearest' });
  }

  input.addEventListener('input', function () { show(input.value); });
  input.addEventListener('keydown', function (e) {
    if (e.key === 'ArrowDown') { e.preventDefault(); move(1); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); move(-1); }
    else if (e.key === 'Enter') {
      var first = results.querySelector('a.active') || results.querySelector('a');
      if (first) { location.hash = first.getAttribute('href'); input.blur(); }
    } else if (e.key === 'Escape') {
      input.value = '';
      hide();
      input.blur();
    }
  });
  document.addEventListener('click', function (e) {
    if (!e.target.closest('.search')) hide();
  });
  document.addEventListener('keydown', function (e) {
    var typing = /^(INPUT|TEXTAREA|SELECT)$/.test(document.activeElement.tagName);
    if (e.key === '/' && !typing) { e.preventDefault(); input.focus(); input.select(); }
  });

  // Текущий раздел подсвечен в оглавлении
  if ('IntersectionObserver' in window) {
    var timers = {};
    var observer = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        var id = entry.target.id;
        clearTimeout(timers[id]);
        if (!entry.isIntersecting) return;
        timers[id] = setTimeout(function () {
          links.forEach(function (a) {
            a.classList.toggle('active', a.getAttribute('href') === '#' + id);
          });
        }, 80);
      });
    }, { rootMargin: '-5% 0px -75% 0px' });
    document.querySelectorAll('article h2, article h3').forEach(function (h) { observer.observe(h); });
  }
})();
