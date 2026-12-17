import { messages } from '../messages.js'
import { Management, type ManagementResult } from '../management.js'
import { Exit } from './render.js'

export function presentManagement(result: ManagementResult, json: boolean) {
  const code = result.checks?.some(c => !c.ok) ? Exit.failed : Exit.ok
  if (json) console.log(JSON.stringify({ ...result, code }))
  else {
    if (result.servers) {
      for (const s of result.servers) console.log(s.id, s.version, s.pids.length ? 'PID ' + s.pids.join(',') : messages.stopped)
      if (!result.servers.length) console.log(messages.noService)
    } else if (result.packages) console.log(messages.manage[result.command], result.packages.join(' '))
    else console.log(messages.manage[result.command] + ' il ' + result.version + ' · ' + result.method)
    for (const check of result.checks ?? []) console.log(check.ok ? '✓' : '✗', check.name, check.detail)
    if (result.command === Management.doctor && code === Exit.failed) console.error(messages.repair)
  }
  return code
}
