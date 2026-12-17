import { serve } from './core/daemon.js'
import { dispatch } from './core/dispatch.js'
import { registry } from './registry.js'
import type { Invocation, Result } from './modules/code/contracts.js'

serve((request: Invocation, ctx) => dispatch<Invocation, Result>(registry, request, ctx))
