const vscode = require('vscode')
const { suggest, needsInput } = require('./suggest')

exports.activate = context => {
  const output = vscode.window.createOutputChannel("Ratato")
  context.subscriptions.push(output, vscode.commands.registerCommand("ratato.run", () => runFile(output)))
  context.subscriptions.push(vscode.languages.registerCompletionItemProvider('ratato', {
    provideCompletionItems(document, position) {
      const source = document.getText(new vscode.Range(0, 0, position.line, position.character))
      return suggest(source).map(name => new vscode.CompletionItem(name, vscode.CompletionItemKind.Text))
    }
  }, '.'))
}

async function runFile(output) {
  const doc = vscode.window.activeTextEditor?.document
  if (!vscode.workspace.isTrusted || doc?.languageId !== 'ratato' || doc.uri.scheme !== 'file') return
  if (doc.isDirty && !(await doc.save())) return
  const path = require('path')
  const folder = vscode.workspace.getWorkspaceFolder(doc.uri)
  const executable = vscode.workspace.getConfiguration('ratato').get('executable', 'rat')
  // Панель вывода не принимает stdin. Передаём путь отдельным аргументом без shell.
  if (needsInput(doc.getText())) {
    const process = new vscode.ProcessExecution(executable, ['run', doc.fileName], {
      cwd: folder?.uri.fsPath || path.dirname(doc.fileName)
    })
    const task = new vscode.Task({ type: 'ratato' }, folder || vscode.TaskScope.Global,
      'Диалог', 'Ratato', process)
    task.presentationOptions = { focus: true, reveal: vscode.TaskRevealKind.Always }
    return vscode.tasks.executeTask(task)
  }
  const child = require('child_process').spawn(executable, ['run', doc.fileName], {
    cwd: folder?.uri.fsPath || path.dirname(doc.fileName), stdio: ['ignore', 'pipe', 'pipe']
  })
  output.clear()
  output.show(true)
  output.appendLine('▶ ' + doc.fileName)
  for (const stream of [child.stdout, child.stderr]) {
    stream.setEncoding('utf8')
    stream.on('data', text => output.append(text))
  }
  return new Promise(resolve => {
    child.on('error', error => output.appendLine(error.message + ' — проверьте ratato.executable'))
    child.on('close', code => {
      output.appendLine('Код завершения: ' + code)
      resolve(code)
    })
  })
}
