/** Slash commands: a message starting with `/name` runs a command instead of being sent. */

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

/** A command line as typed: the command, or the name of one there isn't, and what follows it. */
export type Parsed = { command: Command; args: string } | { unknown: string }

/** The command a message runs, or null when it's a message. */
export function parseCommand(text: string): Parsed | null {
  const match = /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(text.trim())
  if (!match) return null
  const [, name, args = ''] = match
  const command = COMMANDS.find((command) => command.name === name)
  return command ? { command, args: args.trim() } : { unknown: name }
}

/** The commands the text could be the start of: while it's `/` and part of a name. */
export function matchCommands(text: string): Command[] {
  const match = /^\/(\S*)$/.exec(text)
  if (!match) return []
  return COMMANDS.filter((command) => command.name.startsWith(match[1]))
}
