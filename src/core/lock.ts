import lockfile from 'proper-lockfile'

const minute = 60_000
const options = {
  realpath: false,
  stale: minute,
  retries: { retries: 900, minTimeout: 100, maxTimeout: 1000 }
}

export async function exclusive<T>(path: string, work: () => Promise<T>) {
  const release = await lockfile.lock(path, options)
  try {
    return await work()
  } finally {
    await release()
  }
}
