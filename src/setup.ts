import { install } from './install.js'
import { Engines } from './modules/code/providers/jvm-config.js'

const [, , mode, flag, accepted] = process.argv
if (mode === Engines.idea) await (await import('./modules/code/providers/jvm-install.js')).installIdea(flag, accepted)
else install()
