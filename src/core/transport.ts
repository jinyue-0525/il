import { constants } from 'node:http2'
import { messages } from '../messages.js'
import { fork } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, unlinkSync } from 'node:fs'
import { request } from 'node:http'
import { join } from 'node:path'
import { cache, endpoint, socketPath, SocketExtension } from './workspace.js'
import { exclusive } from './lock.js'
import { windows } from './platform.js'

export function sockets() {
  return existsSync(cache) ? readdirSync(cache).filter(s => s.endsWith(SocketExtension)).map(name => join(cache, name)) : []
}

function send<R>(socket: string, input: unknown, signal?: AbortSignal) {
  return new Promise<R>((resolve, reject) => {
    const req = request({ socketPath: endpoint(socket), method: 'POST', agent: false, signal }, res => {
      let text = ''
      res.setEncoding('utf8')
      res.on('data', data => {
        text += data
        while (text.includes('\n')) {
          const end = text.indexOf('\n')
          console.error(JSON.parse(text.slice(0, end)).message)
          text = text.slice(end + 1)
        }
      })
      res.on('error', reject)
      res.on('end', () => {
        const value = JSON.parse(text)
        if (res.statusCode !== constants.HTTP_STATUS_OK || value.error) reject(new Error(value.error))
        else resolve(value)
      })
    })
    req.on('error', reject)
    req.end(JSON.stringify(input))
  })
}

export function invoke<R>(root: string, input: unknown, start: true): Promise<R>
export function invoke<R>(root: string, input: unknown, start: false, socket: string): Promise<R | undefined>
export async function invoke<R>(root: string, input: unknown, start: boolean, socket = socketPath(root), signal?: AbortSignal) {
  if (existsSync(socket)) {
    try { return await send<R>(socket, input, signal) }
    catch (e) {
      const code = e instanceof Error && 'code' in e ? e.code : undefined
      if (code !== 'ECONNREFUSED' && code !== 'ENOENT') throw e
      if ((windows || code === 'ECONNREFUSED') && existsSync(socket)) unlinkSync(socket)
    }
  }
  if (!start) return
  mkdirSync(cache, { recursive: true, mode: 0o700 })
  await exclusive(socket, async () => {
    if (existsSync(socket)) return
    await new Promise<void>((resolve, reject) => {
      const child = fork(new URL('../daemon.js', import.meta.url), [], { cwd: root, stdio: 'ignore', detached: true, windowsHide: true })
      child.on('error', reject)
      child.once('exit', code => reject(new Error(messages.daemonFailed + ' ' + code)))
      child.once('message', () => { child.disconnect(); child.unref(); resolve() })
    })
  })
  return send<R>(socket, input, signal)
}
