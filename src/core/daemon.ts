import { constants } from 'node:http2'
import { createServer } from 'node:http'
import { rmSync, writeFileSync } from 'node:fs'
import { endpoint, socketPath, Workspace } from './workspace.js'
import { windows } from './platform.js'
import { errorText, type RequestContext } from './dispatch.js'

const reapIntervalMs = 5_000

export function serve<I>(handle: (request: I, context: RequestContext) => Promise<unknown>) {
  const workspace = new Workspace(process.cwd())
  const socket = socketPath(workspace.root)
  const close = () => {
    if (windows && server.listening) rmSync(socket, { force: true })
    server.close()
  }
  const server = createServer(async (req, res) => {
    const task = workspace.begin()
    res.once('close', () => { if (!res.writableEnded) task.cancel() })
    try {
      req.setEncoding('utf8')
      let input = ''
      for await (const data of req) input += data
      const progress = (message: string) => res.write(JSON.stringify({ message }) + '\n')
      const result = await handle(JSON.parse(input), { workspace, signal: task.signal, progress })
      res.end(JSON.stringify(result))
    } catch (e) {
      if (!res.headersSent) res.writeHead(constants.HTTP_STATUS_INTERNAL_SERVER_ERROR)
      res.end(JSON.stringify({ error: errorText(e) }))
    } finally {
      task.finish()
      if (!workspace.active) close()
    }
  })
  server.once('error', (err: NodeJS.ErrnoException) => {
    if (err.code !== 'EADDRINUSE') throw err
    process.send?.('shared')
  })
  server.listen(endpoint(socket), () => {
    // Named pipes do not appear in the filesystem used for status --all.
    if (windows) writeFileSync(socket, String(process.pid))
    process.send?.('ready')
  })
  const idle = setInterval(async () => {
    await workspace.reap()
    if (!workspace.active) close()
  }, reapIntervalMs)
  idle.unref()
  server.on('close', async () => {
    clearInterval(idle)
    await workspace.close()
    // Native grammars remain mapped on Windows until this process exits.
    if (windows) process.exit(0)
  })
  process.on('SIGTERM', close)
}
