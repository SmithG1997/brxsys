import type { Tone } from '@brxsys/ui-kit'
import {
  ArrowRightToLine,
  Bot,
  Eye,
  FileText,
  Flag,
  GitPullRequest,
  Hammer,
  Merge,
  Play,
  Rocket,
  Search,
  ShieldCheck,
  Split,
  SquareCheck,
  TestTube,
  Wrench,
  type LucideIcon,
} from '@brxsys/ui-kit/icons'
import type { Column, NodeConfig, NodeInput, NodeKind, Pipeline, PipelineInput } from './api'

/** A column's pipeline as the editor holds it until it's saved: nodes go by key. */
export type Draft = PipelineInput
export type DraftNode = NodeInput
export type DraftEdge = Draft['edges'][number]

/** The icons an agent step can have. */
export const STEP_ICONS: Record<string, LucideIcon> = {
  bot: Bot,
  hammer: Hammer,
  wrench: Wrench,
  eye: Eye,
  check: SquareCheck,
  test: TestTube,
  review: Search,
  shield: ShieldCheck,
  pr: GitPullRequest,
  docs: FileText,
  deploy: Rocket,
}

/** Each kind of node: how it's called and drawn, and what it does. */
export const KINDS: Record<NodeKind, { label: string; icon: LucideIcon; tone: Tone; hint: string }> = {
  start: {
    label: 'Task enters',
    icon: Play,
    tone: 'accent',
    hint: 'Where a run starts, when a task enters the column. Link it to several nodes to start them together.',
  },
  agent: {
    label: 'Agent step',
    icon: Bot,
    tone: 'accent',
    hint: 'An agent session with a prompt. It ends as succeeded, needing an answer, or failed, and each goes on along its own links.',
  },
  parallel: {
    label: 'Parallel',
    icon: Split,
    tone: 'blue',
    hint: 'Goes on along all its branches at once.',
  },
  join: {
    label: 'Wait for all',
    icon: Merge,
    tone: 'blue',
    hint: 'Waits until every link coming in has arrived, e.g. the branches of a Parallel, then goes on.',
  },
  move: {
    label: 'Move to column',
    icon: ArrowRightToLine,
    tone: 'green',
    hint: 'An end: moves the task to a column, e.g. Review or Clarification needed. The run ends as succeeded or failed.',
  },
  fail: {
    label: 'Flag the task',
    icon: Flag,
    tone: 'rose',
    hint: 'An end: the run fails, and the task is flagged where it is.',
  },
}

/** The kinds that can be added; a pipeline has its one start from the beginning. */
export const ADDABLE: NodeKind[] = ['agent', 'parallel', 'join', 'move', 'fail']

/** The outputs a node has, which links leave from; the backend has the same. */
export function outputs(node: Pick<DraftNode, 'kind' | 'config'>): string[] {
  switch (node.kind) {
    case 'start':
    case 'join':
      return ['next']
    case 'agent':
      return ['success', 'question', 'failure']
    case 'parallel':
      return Array.from({ length: node.config.branches ?? 2 }, (_, i) => `branch-${i + 1}`)
    default:
      return []
  }
}

export function portLabel(port: string): string {
  if (port === 'success') return 'Succeeded'
  if (port === 'question') return 'Needs an answer'
  if (port === 'failure') return 'Failed'
  if (port.startsWith('branch-')) return `Branch ${port.slice(7)}`
  return 'Then'
}

export function portTone(port: string): Tone {
  if (port === 'success') return 'green'
  if (port === 'question') return 'peach'
  if (port === 'failure') return 'rose'
  return 'neutral'
}

/** The arrows' colours, as SVG markers can't take CSS variables (the ui-kit's light tokens). */
export const PORT_COLORS: Record<string, string> = { green: '#3c9467', peach: '#c9731f', rose: '#c94d63', neutral: '#a59dac' }

/** What a node is called on the canvas. */
export function nodeTitle(node: DraftNode, columns: Column[]): string {
  if (node.kind === 'start') return 'Task enters'
  if (node.kind === 'move') {
    const column = columns.find((c) => c.id === node.target_column_id)
    return column ? `Move to ${column.name}` : 'Move to…'
  }
  return node.name || KINDS[node.kind].label
}

const START: DraftNode = { id: null, key: 'start', kind: 'start', name: '', x: 40, y: 160, config: {}, target_column_id: null }

/** A saved pipeline as a draft. One never saved gets its start node. */
export function toDraft(pipeline: Pipeline): Draft {
  const nodes = pipeline.nodes.map((node) => ({ ...node, key: String(node.id) }) as DraftNode)
  return {
    enabled: pipeline.enabled,
    nodes: nodes.some((n) => n.kind === 'start') ? nodes : [START, ...nodes],
    edges: pipeline.edges.map(({ from, port, to }) => ({ from: String(from), port, to: String(to) })),
  }
}

export const sameDraft = (a: Draft, b: Draft) => JSON.stringify(a) === JSON.stringify(b)

export const edgeId = (edge: DraftEdge) => `${edge.from}:${edge.port}>${edge.to}`

let fresh = 0
const newKey = () => `new-${Date.now().toString(36)}-${++fresh}`

const DEFAULTS: Record<NodeKind, () => { name: string; config: NodeConfig }> = {
  start: () => ({ name: '', config: {} }),
  agent: () => ({ name: '', config: { prompt: '', color: 'accent', icon: 'bot', model: '', approvals: 'relaxed', max_rounds: 3 } }),
  parallel: () => ({ name: 'Parallel', config: { branches: 2 } }),
  join: () => ({ name: 'Wait for all', config: {} }),
  move: () => ({ name: '', config: { outcome: 'success' } }),
  fail: () => ({ name: 'Flag the task', config: {} }),
}

/** A new node at a place, moved down until it doesn't sit on another. */
export function addNode(draft: Draft, kind: NodeKind, x: number, y: number): [Draft, string] {
  const { name, config } = DEFAULTS[kind]()
  const steps = draft.nodes.filter((n) => n.kind === 'agent').length
  while (draft.nodes.some((n) => Math.abs(n.x - x) < 200 && Math.abs(n.y - y) < 110)) y += 130
  const node: DraftNode = {
    id: null,
    key: newKey(),
    kind,
    name: kind === 'agent' ? `Step ${steps + 1}` : name,
    x,
    y,
    config,
    target_column_id: null,
  }
  return [{ ...draft, nodes: [...draft.nodes, node] }, node.key]
}

/** A copy of a node below it, without its links. */
export function duplicateNode(draft: Draft, key: string): [Draft, string] {
  const node = draft.nodes.find((n) => n.key === key)!
  const copy = { ...node, id: null, key: newKey(), name: node.name ? `${node.name} (copy)`.slice(0, 60) : '', y: node.y + 130 }
  return [{ ...draft, nodes: [...draft.nodes, copy] }, copy.key]
}

export function updateNode(draft: Draft, key: string, changes: Partial<DraftNode>): Draft {
  return { ...draft, nodes: draft.nodes.map((n) => (n.key === key ? { ...n, ...changes } : n)) }
}

/** Fewer branches drop the links out of the ones gone. */
export function setBranches(draft: Draft, key: string, branches: number): Draft {
  const next = updateNode(draft, key, { config: { ...draft.nodes.find((n) => n.key === key)!.config, branches } })
  const kept = new Set(Array.from({ length: branches }, (_, i) => `branch-${i + 1}`))
  return { ...next, edges: next.edges.filter((e) => e.from !== key || kept.has(e.port)) }
}

export function removeNode(draft: Draft, key: string): Draft {
  if (draft.nodes.find((n) => n.key === key)?.kind === 'start') return draft
  return {
    ...draft,
    nodes: draft.nodes.filter((n) => n.key !== key),
    edges: draft.edges.filter((e) => e.from !== key && e.to !== key),
  }
}

export function addEdge(draft: Draft, edge: DraftEdge): Draft {
  if (draft.edges.some((e) => edgeId(e) === edgeId(edge))) return draft
  return { ...draft, edges: [...draft.edges, edge] }
}

export function removeEdge(draft: Draft, id: string): Draft {
  return { ...draft, edges: draft.edges.filter((e) => edgeId(e) !== id) }
}

/**
 * Why a link can't be made, or null. Loops are fine through an agent step (feedback: a failed
 * check to a fixer and back), as steps have a round limit; a loop of only parallels and waits
 * would go round forever, so it's refused, as the backend does.
 */
export function linkProblem(draft: Draft, from: string, port: string, to: string): string | null {
  if (from === to) return 'A node can’t link to itself.'
  const kind = (key: string) => draft.nodes.find((n) => n.key === key)?.kind
  if (kind(to) === 'start') return 'Nothing links into “Task enters”.'
  if (draft.edges.some((e) => e.from === from && e.port === port && e.to === to)) return 'They’re linked already.'
  const plain = (key: string) => kind(key) !== 'agent'
  if (plain(from) && plain(to)) {
    const seen = new Set<string>()
    const reaches = (key: string): boolean => {
      if (key === from) return true
      if (seen.has(key)) return false
      seen.add(key)
      return draft.edges.some((e) => e.from === key && plain(e.to) && reaches(e.to))
    }
    if (reaches(to)) return 'That makes a loop with no agent step in it, which would go round forever.'
  }
  return null
}

/** Lays the nodes out in columns by how many links they are from the start. */
export function tidy(draft: Draft): Draft {
  const start = draft.nodes.find((n) => n.kind === 'start')
  const depth = new Map<string, number>()
  if (start) {
    depth.set(start.key, 0)
    const queue = [start.key]
    while (queue.length) {
      const key = queue.shift()!
      for (const e of draft.edges.filter((e) => e.from === key && !depth.has(e.to))) {
        depth.set(e.to, depth.get(key)! + 1)
        queue.push(e.to)
      }
    }
  }
  const last = Math.max(0, ...depth.values()) + 1
  const layers: DraftNode[][] = []
  for (const node of [...draft.nodes].sort((a, b) => a.y - b.y || a.x - b.x)) (layers[depth.get(node.key) ?? last] ??= []).push(node)
  const tallest = Math.max(1, ...layers.map((l) => l?.length ?? 0))
  const place = new Map<string, [number, number]>()
  layers.forEach((layer, d) => {
    const offset = ((tallest - layer.length) * 150) / 2
    layer.forEach((node, i) => place.set(node.key, [40 + d * 290, 40 + offset + i * 150]))
  })
  return {
    ...draft,
    nodes: draft.nodes.map((n) => {
      const [x, y] = place.get(n.key)!
      return { ...n, x, y }
    }),
  }
}

/** The first line of a prompt, for a step on the canvas. */
export const promptLine = (prompt: string | undefined) => prompt?.trim().split('\n')[0] || 'No prompt yet'
