import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { createReadStream, existsSync, readFileSync } from 'node:fs'
import { mkdir, mkdtemp, rename, rm, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { promisify } from 'node:util'
import lockfile from 'proper-lockfile'
import { dataDirectory, executable, tar, windows } from '../../../core/platform.js'
import { messages } from './messages.js'

export const store = join(dataDirectory, 'packages')
export const run = promisify(execFile)
const minute = 60_000
const lockOptions = {
  realpath: false,
  stale: minute,
  retries: { retries: 900, minTimeout: 100, maxTimeout: 1000 }
}
const curl = windows ? join(dirname(tar), executable('curl')) : '/usr/bin/curl'
const https = ['-qfsSL', '--proto', '=https']

export function readJson<T>(file: string): T {
  return JSON.parse(readFileSync(file, 'utf8'))
}

export async function writeJson(file: string, value: unknown) {
  const partial = file + '.part'
  await writeFile(partial, JSON.stringify(value))
  await rename(partial, file)
}

export async function withLock<T>(dir: string, work: () => Promise<T>) {
  await mkdir(dirname(dir), { recursive: true })
  const release = await lockfile.lock(dir, lockOptions)
  try {
    await mkdir(dir, { recursive: true })
    return await work()
  } finally {
    await release()
  }
}

export async function stage(dest: string, populate: (dir: string) => Promise<void>) {
  if (existsSync(dest)) return
  const dir = await mkdtemp(dest + '-')
  try {
    await populate(dir)
    await rename(dir, dest)
  } finally {
    await rm(dir, { recursive: true, force: true })
  }
}

export async function getText(url: string) {
  const { stdout } = await run(curl, [...https, url], { cwd: store, windowsHide: true })
  return stdout
}

export async function download(url: string, file: string, checksum: string, algorithm = 'sha256') {
  await run(curl, [...https, url, '-o', file], { cwd: dirname(file), windowsHide: true })
  const hash = createHash(algorithm)
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  if (hash.digest('hex') !== checksum) throw new Error(messages.checksum + ' ' + url)
}

export async function extract(file: string, dir: string, strip = 0) {
  await run(tar, ['-xf', file, '--strip-components=' + strip, '-C', dir], { cwd: dirname(file), windowsHide: true })
  await rm(file)
}
