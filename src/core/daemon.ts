import { constants } from 'node:http2'
import { createServer } from 'node:http'
import { socketPath, Workspace } from './workspace.js'
import { errorText, type RequestContext } from './dispatch.js'

const reapIntervalMs = 5_000

export function serve<I>(handle: (request: I, context: RequestContext) => Promise<unknown>) {
  const workspace = new Workspace(process.cwd())
  const server = createServer(async (req, res) => {
    const task = workspace.begin()
    res.once('close', () => { if (!res.writableEnded) task.cancel() })
    try {
      req.setEncoding('utf8')
      let input = ''
      for await (const data of req) input += data
      const result = await handle(JSON.parse(input), { workspace, signal: task.signal })
      res.end(JSON.stringify(result))
    } catch (e) {
      res.writeHead(constants.HTTP_STATUS_INTERNAL_SERVER_ERROR)
      res.end(JSON.stringify({ error: errorText(e) }))
    } finally {
      task.finish()
      if (!workspace.active) server.close()
    }
  })
  server.once('error', (err: NodeJS.ErrnoException) => {
    if (err.code !== 'EADDRINUSE') throw err
    process.send?.('shared')
  })
  server.listen(socketPath(workspace.root), () => process.send?.('ready'))
  const idle = setInterval(async () => {
    await workspace.reap()
    if (!workspace.active) server.close()
  }, reapIntervalMs)
  idle.unref()
  server.on('close', () => { clearInterval(idle); void workspace.close() })
  process.on('SIGTERM', () => server.close())
}
