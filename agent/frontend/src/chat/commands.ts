/** Slash commands: a message starting with a command's `/name` runs it instead of being sent. Any
 * other message is sent, also one that starts with `/` (e.g. a path). */

export type CommandName = 'compact'

export type Command = {
  name: CommandName
  /** What it takes after its name, for the menu; empty when nothing. */
  args: string
  description: string
}

export const COMMANDS: Command[] = [
  {
    name: 'compact',
    args: '[what to focus on]',
    description: 'Summarize the conversation; the model goes on from the summary',
  },
]

/** The command a message runs, with what follows its name; null when it's a message. */
export function parseCommand(text: string): { command: Command; args: string } | null {
  const match = /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(text.trim())
  if (!match) return null
  const [, name, args = ''] = match
  const command = COMMANDS.find((command) => command.name === name)
  return command ? { command, args: args.trim() } : null
}

/** The commands the text could be the start of: while it's `/` and part of a name. */
export function matchCommands(text: string): Command[] {
  const match = /^\/(\S*)$/.exec(text)
  if (!match) return []
  return COMMANDS.filter((command) => command.name.startsWith(match[1]))
}
