const modules = new Map([
  ['math', ['sqrt','sin','cos']],
  ['random', ['seed','randint','random']],
  ['fs', ['read','write']],
  ['json', ['parse','stringify']],
  ['text', ['codepoint']]
])
const words = 'fn async await parallel sleep cancel return true false None and or not if else while for in class import from as break continue assert try except finally switch case default test print println read range std'.split(' ')

function suggest(source) {
  // Убираем литералы и комментарии до поиска имён, сохраняя переносы.
  let blocked = false
  const code = source.replace(/#.*|\/\*[\s\S]*?(?:\*\/|$)|"(?:\\[^\r\n]|[^"\\\r\n])*("?)/g,
    (token, quote, offset) => {
      if (offset + token.length === source.length) {
        blocked = token.startsWith('#') || (token.startsWith('/*') ? token.length < 4 || !token.endsWith('*/') : !quote)
      }
      return token.replace(/[^\r\n]/g, ' ')
    })
  if (blocked) return []
  const prefix = code.match(/\w*$/)[0]
  const before = code.slice(0, code.length - prefix.length)
  const filter = list => [...list].filter(name => name.startsWith(prefix))
  const from = before.match(/\bfrom\s+std\.(\w+)\s+import[ \t]+$/)
  if (from) return filter(modules.get(from[1]) || [])
  const dot = before.match(/(\w+)\.$/)
  const names = new Set(words)
  const aliases = new Map()
  for (const [, mod, alias] of before.matchAll(/\bimport\s+std\.(\w+)(?:\s+as\s+(\w+))?/g)) {
    aliases.set(alias || mod, mod)
    names.add(alias || mod)
  }
  if (dot) {
    if (dot[1] === 'std') return filter(modules.keys())
    return filter(modules.get(aliases.get(dot[1])) || ['length','push','pop','map','filter','reduce','parallel'])
  }
  for (const [, name, variable] of before.matchAll(/\b(?:fn|class|for|as|import)\s+([A-Za-z_]\w*)|\b([A-Za-z_]\w*)\s*=(?![=>])/g)) {
    names.add(name || variable)
  }
  for (const [, params] of before.matchAll(/\b(?:fn|class)\s+\w+\s*\(([^)]*)\)/g)) {
    for (const param of params.match(/[A-Za-z_]\w*/g) || []) names.add(param)
  }
  return filter(names)
}
function needsInput(source) {
  return /\bread\b|^\s*(?:import|from)\s/m.test(source)
}
module.exports = { suggest, needsInput }
