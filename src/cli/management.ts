import { messages } from '../messages.js'
import { Management, type ManagementResult } from '../management.js'
import { Exit } from './render.js'

export function presentManagement(result: ManagementResult, json: boolean) {
  const code = result.checks?.some(c => !c.ok) ? Exit.failed : Exit.ok
  if (json) console.log(JSON.stringify({ ...result, code }))
  else {
    console.log(messages.manage[result.command] + ' il ' + result.version + ' · ' + result.method)
    for (const check of result.checks ?? []) console.log(check.ok ? '✓' : '✗', check.name, check.detail)
    if (result.command === Management.doctor && code === Exit.failed) console.error(messages.repair)
  }
  return code
}
