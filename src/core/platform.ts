import { homedir } from 'node:os'
import { isAbsolute, join, relative, sep } from 'node:path'

export const windows = process.platform === 'win32'
export const macOS = process.platform === 'darwin'
export const platformName = windows ? 'Windows' : 'macOS'
export const home = homedir()
export const dataDirectory = windows
  ? join(process.env.LOCALAPPDATA ?? join(home, 'AppData/Local'), 'il')
  : join(home, '.local/share/il')
export const cacheDirectory = windows ? join(dataDirectory, 'cache') : join(home, 'Library/Caches/il')
export const binDirectory = windows ? join(dataDirectory, 'bin') : join(home, '.local/bin')
export const executable = (name: string) => windows ? name + '.exe' : name
export const tar = windows ? join(process.env.SystemRoot ?? 'C:\\Windows', 'System32/tar.exe') : 'tar'
export const portablePath = (file: string) => windows ? file.replaceAll(sep, '/') : file
export const pathKey = (file: string) => windows ? file.toLowerCase() : file

export function inProject(root: string, file: string) {
  const path = relative(root, file)
  return !isAbsolute(path) && path !== '..' && !path.startsWith('..' + sep)
}
