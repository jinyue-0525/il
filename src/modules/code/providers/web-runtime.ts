import { realpathSync } from 'node:fs'
import { registerHooks } from 'node:module'
import { fileURLToPath } from 'node:url'
import { inProject } from '../../../core/platform.js'
import { messages } from '../../../messages.js'
import { store } from '../packages/storage.js'

// Vue compiler options may name executable plugins. Only load modules from the managed installation.
const root = realpathSync(store)
registerHooks({
  resolve(specifier, context, nextResolve) {
    const result = nextResolve(specifier, context)
    if (result.url.startsWith('file:') && !inProject(root, fileURLToPath(result.url))) {
      throw new Error(messages.externalPlugin)
    }
    return result
  }
})
