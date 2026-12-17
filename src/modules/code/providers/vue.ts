import { pathToFileURL } from 'node:url'
import { ExecuteCommandRequest } from 'vscode-languageserver-protocol/node'
import { errorText } from '../../../core/dispatch.js'
import { messages } from '../../../messages.js'
import { WebEngine } from '../languages.js'
import type { LanguageServerProvider } from '../provider.js'
import { web, tsserverRequest } from './typescript.js'

type Request = [sequence: number, command: string, args: { file: string } | unknown[]]
interface Response { body?: unknown }

const bridge = {
  request: 'tsserver/request',
  response: 'tsserver/response',
} as const

export const vue: LanguageServerProvider = {
  ...web,
  auxiliary: true,
  async initialize(connection, fail, peer) {
    connection.onNotification(bridge.request, ([sequence, command, args]: Request) => {
      const respond = (body: unknown) => connection.sendNotification(bridge.response, [sequence, body])
      return peer(WebEngine.typescript, async session => {
        if (!session.capabilities.executeCommandProvider?.commands.includes(tsserverRequest)) {
          throw new Error(messages.unsupported + ' ' + tsserverRequest)
        }
        if (!Array.isArray(args)) await session.open(pathToFileURL(args.file).href)
        return session.request<Response>(ExecuteCommandRequest.method, {
          command: tsserverRequest, arguments: [command, args]
        })
      }).then(result => respond(result?.body), error => {
        fail(errorText(error))
        return respond(null)
      })
    })
  }
}
