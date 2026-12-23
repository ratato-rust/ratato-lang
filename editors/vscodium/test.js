const assert = require('node:assert/strict')
const { suggest } = require('./suggest')
assert.deepEqual(suggest(''), suggest(''))
assert.deepEqual(suggest('import std.math as m\r\n    m.s'), ['sqrt','sin'])
assert.deepEqual(suggest('from std.json import '), ['parse','stringify'])
for (const s of ['# print', '/* a\n b', 'print("Привет #']) assert.deepEqual(suggest(s), [])
assert(suggest('fn sum(n) {\n total = 0\n ').includes('total'))
assert(suggest('fn sum(n) {\n ').includes('n'))
assert(suggest('print("#") // 2\n').includes('fn'))
assert.deepEqual(suggest('import std.math as m\nm.'), ['sqrt','sin','cos'])
assert.deepEqual(suggest('std.'), ['math','random','fs','json','text'])
assert.deepEqual(suggest('constructor.'), ['length','push','pop','map','filter','reduce','parallel'])
const manifest = require('./package.json')
assert(manifest.contributes.keybindings.some(k =>
  k.command === 'editor.action.triggerSuggest' && k.mac === 'cmd+alt+j' &&
  k.when === 'isMac && editorTextFocus && editorLangId == ratato && !editorReadonly'))
assert(manifest.contributes.keybindings.some(k => k.command === 'ratato.run' && k.mac === 'cmd+enter'))

assert(suggest('name = rea').includes('read'))
assert.deepEqual(suggest('import std.text as t\nt.co'), ['codepoint'])
assert(Object.values(require('./snippets.json')).some(s => s.prefix === 'ifelse'))

for (const word of ['async','await','parallel','sleep','cancel']) assert(suggest(word.slice(0,3)).includes(word))
assert(suggest('numbers.par').includes('parallel'))

const { needsInput } = require('./suggest')
assert(needsInput('name = read "Имя? "'))
assert(needsInput('name = read()'))
assert(needsInput('name = read'))
assert(needsInput('from dialog import ask'))
assert(suggest('prin').includes('println'))
assert(!needsInput('print "Привет!"'))
assert(!suggest('en').includes('end'))
const indentation = require('./language.json').indentationRules
assert(new RegExp(indentation.increaseIndentPattern).test('if answer == "да"'))
assert(new RegExp(indentation.decreaseIndentPattern).test('    end'))
assert(!new RegExp(indentation.increaseIndentPattern).test('fn double(x) = x * 2'))

for (const snippet of Object.values(require('./snippets.json'))) {
  if (!Array.isArray(snippet.body)) continue
  assert(snippet.body[0].endsWith('{'), snippet.prefix)
  assert.equal(snippet.body.at(-1), '}')
}
assert(new RegExp(indentation.increaseIndentPattern).test('} else {'))
assert(new RegExp(indentation.decreaseIndentPattern).test('    }'))

const templates = Object.values(require('./snippets.json'))
function expandList(prefix, edits = {}) {
  const snippet = templates.find(s => [s.prefix].flat().includes(prefix))
  assert(snippet, prefix)
  const fields = {0: '', 1: 'scores', ...edits}
  return [snippet.body].flat().join('\n')
    .replace(/\$\{(\d+):([^}]+)\}/g, (_, id, value) => fields[id] ??= value)
    .replace(/\$(\d+)/g, (_, id) => fields[id])
}
assert.equal(expandList('arr'), 'scores = [1, 2, 3]')
assert.equal(expandList('arrpush'), 'scores.push(4)')
assert.equal(expandList('arrset'), 'scores[0] = 10')
assert.equal(expandList('arrget'), 'print scores[0]')
assert.equal(expandList('arrlen'), 'print scores.length')
assert.equal(expandList('arrfor'), 'for item in scores {\n\tprintln item\n}')
assert.equal(expandList('arrfull'), 'scores = [1, 2, 3]\nscores.push(4)\nscores[0] = 10\nfor item in scores {\n\tprintln item\n}')

for (const name of ['bubble', 'selection', 'insertion', 'gnome', 'oddEven']) {
  const suffix = 'sort' + name.toLowerCase()
  const code = expandList('arr' + suffix)
  assert.equal(code, expandList('list' + suffix))
  assert.equal(code, expandList(suffix))
  assert(code.includes('scores = [5, 2, 4, 1, 2]'))
  assert(code.endsWith('print ' + name + 'Sort(scores)'))
  assert(!code.includes('$'))
}

// Передайте путь к rat для проверки программ из шаблонов.
if (process.argv[2]) {
  const fs = require('node:fs')
  const path = require('node:path')
  const { execFileSync } = require('node:child_process')
  const dir = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'rat-sort-'))
  const file = path.join(dir, 'sort.rat')
  try {
    for (const { prefix } of templates.filter(s => Array.isArray(s.prefix) && s.prefix[0].startsWith('arrsort'))) {
      for (const values of [[5, 2, 4, 1, 2], [-3, 0, 7], [4, 3, 2, 1], [1], []]) {
        for (const op of ['>', '<']) {
          const code = expandList(prefix[0], {2: values.join(', '), 3: op, 4: 'reorder'})
          if (!values.length) {
            fs.writeFileSync(file, code + '\n')
            assert.throws(() => execFileSync(process.argv[2], ['run', file], {stdio: 'pipe', timeout: 5000}),
              error => error.stderr.toString().includes('E201'))
          }
          // Фильтр даёт пустой список с известным типом элементов.
          fs.writeFileSync(file, code.replace('= []', '= [0].filter(x => x != 0)') + '\n')
          const result = execFileSync(process.argv[2], ['run', file], {encoding: 'utf8', timeout: 5000})
          const expected = [...values].sort((a, b) => op === '>' ? a - b : b - a)
          assert.deepEqual(JSON.parse(result), expected, prefix[0])
        }
      }
    }
  } finally {
    fs.rmSync(dir, {recursive: true})
  }
}
