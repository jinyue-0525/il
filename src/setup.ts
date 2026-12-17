import { install, installIdea } from './install.js'
import { Engines } from './modules/code/providers/jvm-config.js'

const [, , mode, flag, accepted] = process.argv
if (mode === Engines.idea) installIdea(flag, accepted)
else install()
