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
    hint: 'An agent session with a prompt. It ends as succeeded, needing an answer, or failed, and each goes on along its own links. Link an output to several nodes to run them at once.',
  },
  join: {
    label: 'Join',
    icon: Merge,
    tone: 'blue',
    hint: 'Where several links come into one node. It goes on when all of them have finished, or when one has. Drawing a second link into a node puts one in.',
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
export const ADDABLE: NodeKind[] = ['agent', 'move', 'fail']

/** The outputs a node has, which links leave from; the backend has the same. */
export function outputs(node: Pick<DraftNode, 'kind'>): string[] {
  switch (node.kind) {
    case 'start':
    case 'join':
      return ['next']
    case 'agent':
      return ['success', 'question', 'failure']
    default:
      return []
  }
}

export function portLabel(port: string): string {
  if (port === 'success') return 'Succeeded'
  if (port === 'question') return 'Needs an answer'
  if (port === 'failure') return 'Failed'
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
  if (node.kind === 'join') return node.config.mode === 'any' ? 'Join: any' : 'Join: all'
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
  join: () => ({ name: '', config: { mode: 'all' } }),
  move: () => ({ name: '', config: { outcome: 'success' } }),
  fail: () => ({ name: 'Flag the task', config: {} }),
}

/** A new node at a place, moved down until it doesn't sit on another. */
export function addNode(draft: Draft, kind: NodeKind, x: number, y: number, exact = false): [Draft, string] {
  const { name, config } = DEFAULTS[kind]()
  const steps = draft.nodes.filter((n) => n.kind === 'agent').length
  while (!exact && draft.nodes.some((n) => Math.abs(n.x - x) < 200 && Math.abs(n.y - y) < 110)) y += 130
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

export function removeNode(draft: Draft, key: string): Draft {
  if (draft.nodes.find((n) => n.key === key)?.kind === 'start') return draft
  return foldJoins({
    ...draft,
    nodes: draft.nodes.filter((n) => n.key !== key),
    edges: draft.edges.filter((e) => e.from !== key && e.to !== key),
  })
}

const kindOf = (draft: Draft, key: string) => draft.nodes.find((n) => n.key === key)?.kind

/**
 * Joins left with one link coming in are folded back into direct links from it, and joins with
 * none go. Joins are put in by themselves, so they go by themselves too.
 */
export function foldJoins(draft: Draft): Draft {
  let next = draft
  for (const join of draft.nodes.filter((n) => n.kind === 'join')) {
    const incoming = next.edges.filter((e) => e.to === join.key)
    if (incoming.length > 1) continue
    const out = next.edges.filter((e) => e.from === join.key)
    let edges = next.edges.filter((e) => e.to !== join.key && e.from !== join.key)
    if (incoming.length === 1) {
      const { from, port } = incoming[0]
      for (const e of out) if (!edges.some((x) => x.from === from && x.port === port && x.to === e.to)) edges = [...edges, { from, port, to: e.to }]
    }
    next = { ...next, nodes: next.nodes.filter((n) => n.key !== join.key), edges }
  }
  return next
}

export function addEdge(draft: Draft, edge: DraftEdge): Draft {
  if (draft.edges.some((e) => edgeId(e) === edgeId(edge))) return draft
  return { ...draft, edges: [...draft.edges, edge] }
}

export function removeEdge(draft: Draft, id: string): Draft {
  return foldJoins({ ...draft, edges: draft.edges.filter((e) => edgeId(e) !== id) })
}

/** Whether `to` leads (maybe through others) back to `from`. */
function reaches(draft: Draft, to: string, from: string): boolean {
  const seen = new Set<string>()
  const visit = (key: string): boolean => {
    if (key === from) return true
    if (seen.has(key)) return false
    seen.add(key)
    return draft.edges.some((e) => e.from === key && visit(e.to))
  }
  return visit(to)
}

/** Whether there's a loop of joins only, which would go round forever. */
function joinLoop(draft: Draft): boolean {
  const joins = draft.nodes.filter((n) => n.kind === 'join').map((n) => n.key)
  const only = { ...draft, edges: draft.edges.filter((e) => joins.includes(e.from) && joins.includes(e.to)) }
  return joins.some((j) => only.edges.some((e) => e.from === j && reaches(only, e.to, j)))
}

/**
 * Links an output into a node. A node's input takes one link, so a second one puts a join in front
 * of it, with both going into the join; one more into a node a join feeds goes into that join
 * (when the join feeds only that node). Linking into a join adds to it. A join closing a loop (a
 * fixer back to the check) goes on when any link arrives, as all of them never would; others wait
 * for all. Gives the new draft, or why the link can't be made.
 */
export function connect(draft: Draft, from: string, port: string, to: string): Draft | string {
  if (from === to) return 'A node can’t link to itself.'
  if (kindOf(draft, to) === 'start') return 'Nothing links into “Task enters”.'
  const incoming = draft.edges.filter((e) => e.to === to)
  const same = (e: DraftEdge) => e.from === from && e.port === port
  if (incoming.some(same)) return 'They’re linked already.'
  let next: Draft
  const feeder = incoming.length === 1 && kindOf(draft, incoming[0].from) === 'join' ? incoming[0].from : null
  if (kindOf(draft, to) === 'join' || incoming.length === 0) {
    next = addEdge(draft, { from, port, to })
  } else if (feeder && draft.edges.filter((e) => e.from === feeder).every((e) => e.to === to)) {
    if (draft.edges.some((e) => e.to === feeder && same(e))) return 'They’re linked already.'
    next = addEdge(draft, { from, port, to: feeder })
  } else {
    const target = draft.nodes.find((n) => n.key === to)!
    const loop = reaches(draft, to, from)
    // Close in front of the target's input (halfway down a step), clear of what's left of it.
    const [withJoin, join] = addNode(draft, 'join', target.x - 52, target.y + (target.kind === 'agent' ? 42 : 10), true)
    next = updateNode(withJoin, join, { config: { mode: loop ? 'any' : 'all' } })
    next = {
      ...next,
      edges: [...next.edges.map((e) => (e.to === to ? { ...e, to: join } : e)), { from, port, to: join }, { from: join, port: 'next', to }],
    }
  }
  if (joinLoop(next)) return 'That makes a loop of joins only, which would go round forever.'
  return next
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
