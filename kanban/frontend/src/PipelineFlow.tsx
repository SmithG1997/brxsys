import { Button, cx } from '@brxsys/ui-kit'
import { LayoutGrid, TriangleAlert } from '@brxsys/ui-kit/icons'
import {
  Background,
  Controls,
  Handle,
  MarkerType,
  Panel,
  Position,
  ReactFlow,
  useReactFlow,
  type Connection,
  type Edge as FlowEdge,
  type EdgeChange,
  type Node as FlowNode,
  type NodeChange,
  type NodeProps,
} from '@xyflow/react'
import '@xyflow/react/dist/style.css'
import { memo, useReducer, useRef, type RefObject } from 'react'
import type { Column, NodeKind } from './api'
import {
  ADDABLE,
  edgeId,
  KINDS,
  connect,
  isStep,
  nodeTitle,
  outputs,
  PORT_COLORS,
  portLabel,
  portTone,
  promptLine,
  removeEdge,
  removeNode,
  STEP_ICONS,
  type Draft,
  type DraftNode,
} from './pipeline'

/** What's selected: a node by key, a link by id, or nothing (the pipeline itself). */
export type Selection = { type: 'node'; key: string } | { type: 'edge'; id: string } | null

type Data = { node: DraftNode; title: string; sub: string | null; warning: string | null }
type StepNode = FlowNode<Data, 'step'>

/** A node on the canvas: its kind's icon and title, a line on what it does, and its outputs. */
const NodeView = memo(function NodeView({ data, selected }: NodeProps<StepNode>) {
  const { node, title, sub, warning } = data
  if (node.kind === 'join') {
    // Not a full node: a small circle where links meet, saying whether it waits for all of them.
    const any = node.config.mode === 'any'
    return (
      <div className={cx('flow-join', any && 'flow-join--any', selected && 'flow-join--on')} data-node={node.key} title={title} aria-label={title}>
        <Handle type="target" position={Position.Left} id="in" className="flow-handle flow-handle--in" />
        {any ? 'Any' : 'All'}
        <Handle type="source" position={Position.Right} id="next" className="flow-handle" />
      </div>
    )
  }
  const kind = KINDS[node.kind]
  const step = isStep(node.kind)
  const Icon = step ? (STEP_ICONS[node.config.icon ?? (node.kind === 'script' ? 'terminal' : 'bot')] ?? kind.icon) : kind.icon
  const tone = step ? (node.config.color ?? kind.tone) : kind.tone
  return (
    <div className={cx('flow-node', `flow-node--${node.kind}`, selected && 'flow-node--on')} data-node={node.key}>
      {node.kind !== 'start' && <Handle type="target" position={Position.Left} id="in" className="flow-handle flow-handle--in" />}
      <div className="flow-node-head">
        <span className={`flow-node-icon bx-tone-${tone}`}>
          <Icon aria-hidden />
        </span>
        <strong>{title}</strong>
      </div>
      {warning ? (
        <p className="flow-node-sub flow-node-sub--warn">
          <TriangleAlert aria-hidden /> {warning}
        </p>
      ) : (
        sub && <p className="flow-node-sub">{sub}</p>
      )}
      {outputs(node).length > 0 && (
        <ul className="flow-ports">
          {outputs(node).map((port) => (
            <li key={port} className={`flow-port flow-port--${portTone(port)}`}>
              {portLabel(port)}
              <Handle type="source" position={Position.Right} id={port} className="flow-handle" />
            </li>
          ))}
        </ul>
      )}
    </div>
  )
})

const nodeTypes = { step: NodeView }

function describe(node: DraftNode): Pick<Data, 'sub' | 'warning'> {
  switch (node.kind) {
    case 'start':
      return { sub: null, warning: null }
    case 'agent':
      return { sub: promptLine(node.config.prompt), warning: null }
    case 'script': {
      const script = node.config.script?.trim()
      if (!script) return { sub: null, warning: 'Pick a script' }
      return { sub: node.name.trim() && node.name.trim() !== script ? `Runs ${script}` : 'Runs a script', warning: null }
    }
    case 'join':
      return { sub: null, warning: null }
    case 'move':
      return {
        sub: node.config.outcome === 'failure' ? 'Failed' : 'Succeeded',
        warning: node.target_column_id === null ? 'Pick a column' : null,
      }
    case 'fail':
      return { sub: null, warning: null }
  }
}

type Props = {
  draft: Draft
  columns: Column[]
  selected: Selection
  onSelect: (selection: Selection) => void
  /** Changes go as updates of the latest draft, as React Flow sends several changes at once. */
  onChange: (update: (draft: Draft) => Draft) => void
  onAdd: (kind: NodeKind, x: number, y: number) => void
  onTidy: () => void
  onProblem: (message: string) => void
  /** Only looking (phones): pan and pinch, tap a node to select it, nothing to drag or link. */
  readOnly?: boolean
}

/**
 * The node editor: put nodes anywhere, drag them around, link any output to any node's input.
 * Pan by dragging the background, zoom with the wheel or the controls. Delete or Backspace
 * removes what's selected. Read-only, it's an overview fitted to its box, zoomed out further.
 */
export function PipelineFlow({ draft, columns, selected, onSelect, onChange, onAdd, onTidy, onProblem, readOnly = false }: Props) {
  const box = useRef<HTMLDivElement>(null)
  // The draft is what's kept, so the sizes React Flow measures are kept here, by node key.
  const sizes = useRef(new Map<string, { width: number; height: number }>())
  const [, remeasured] = useReducer((n: number) => n + 1, 0)

  const kindOf = (key: string) => draft.nodes.find((n) => n.key === key)?.kind
  const byKey = new Map(draft.nodes.map((n) => [n.key, n]))

  const nodes: StepNode[] = draft.nodes.map((node) => ({
    id: node.key,
    type: 'step',
    position: { x: node.x, y: node.y },
    data: { node, title: nodeTitle(node, columns), ...describe(node) },
    selected: selected?.type === 'node' && selected.key === node.key,
    deletable: node.kind !== 'start',
    measured: sizes.current.get(node.key),
  }))

  const edges: FlowEdge[] = draft.edges.map((edge) => {
    const color = PORT_COLORS[portTone(edge.port)]
    const from = byKey.get(edge.from)
    const to = byKey.get(edge.to)
    return {
      id: edgeId(edge),
      source: edge.from,
      sourceHandle: edge.port,
      target: edge.to,
      targetHandle: 'in',
      selected: selected?.type === 'edge' && selected.id === edgeId(edge),
      style: { stroke: color },
      markerEnd: { type: MarkerType.ArrowClosed, color, width: 16, height: 16 },
      ariaLabel: from && to ? `Link from ${nodeTitle(from, columns)} (${portLabel(edge.port)}) to ${nodeTitle(to, columns)}` : undefined,
    }
  })

  const onNodesChange = (changes: NodeChange<StepNode>[]) => {
    const moves = new Map<string, { x: number; y: number }>()
    const removed: string[] = []
    let measured = false
    for (const change of changes) {
      if (change.type === 'dimensions' && change.dimensions) {
        sizes.current.set(change.id, change.dimensions)
        measured = true
      } else if (change.type === 'position' && change.position) moves.set(change.id, change.position)
      else if (change.type === 'remove') removed.push(change.id)
      // Deselecting is left to clicks on the background, so a click on a link isn't undone by
      // its node's deselect coming after.
      else if (change.type === 'select' && change.selected) onSelect({ type: 'node', key: change.id })
    }
    if (measured) remeasured()
    if (moves.size || removed.length)
      onChange((current) => {
        let next = moves.size
          ? {
              ...current,
              nodes: current.nodes.map((n) => {
                const at = moves.get(n.key)
                return at ? { ...n, x: Math.round(at.x), y: Math.round(at.y) } : n
              }),
            }
          : current
        for (const key of removed) next = removeNode(next, key)
        return next
      })
    if (removed.length) onSelect(null)
  }

  const onEdgesChange = (changes: EdgeChange[]) => {
    const removed = changes.filter((c) => c.type === 'remove').map((c) => c.id)
    for (const change of changes) if (change.type === 'select' && change.selected) onSelect({ type: 'edge', id: change.id })
    if (removed.length) {
      onChange((current) => removed.reduce(removeEdge, current))
      if (selected?.type === 'edge' && removed.includes(selected.id)) onSelect(null)
    }
  }

  const onConnect = ({ source, sourceHandle, target }: Connection) => {
    if (!sourceHandle) return
    const next = connect(draft, source, sourceHandle, target)
    if (typeof next === 'string') onProblem(next)
    else onChange(() => next)
  }

  return (
    <div className="pipe-flow" ref={box}>
      <ReactFlow
        nodes={nodes}
        edges={edges}
        nodeTypes={nodeTypes}
        onNodesChange={onNodesChange}
        onEdgesChange={onEdgesChange}
        onConnect={onConnect}
        isValidConnection={(c) => c.source !== c.target && kindOf(c.target) !== 'start'}
        onPaneClick={() => onSelect(null)}
        deleteKeyCode={readOnly ? null : ['Backspace', 'Delete']}
        nodesDraggable={!readOnly}
        nodesConnectable={!readOnly}
        multiSelectionKeyCode={null}
        selectionKeyCode={null}
        snapToGrid
        snapGrid={[8, 8]}
        fitView
        fitViewOptions={{ maxZoom: 1, padding: 0.25 }}
        minZoom={readOnly ? 0.1 : 0.3}
        maxZoom={1.6}
      >
        <Background gap={20} size={1.2} />
        <Controls showInteractive={false} />
        {!readOnly && (
          <Panel position="top-left">
            <Palette box={box} draft={draft} selected={selected} onAdd={onAdd} onTidy={onTidy} />
          </Panel>
        )}
      </ReactFlow>
    </div>
  )
}

/** Adds a node: right of the selected one, or in the middle of what's in view. */
function Palette({
  box,
  draft,
  selected,
  onAdd,
  onTidy,
}: {
  box: RefObject<HTMLDivElement | null>
  draft: Draft
  selected: Selection
  onAdd: Props['onAdd']
  onTidy: () => void
}) {
  const flow = useReactFlow()
  const add = (kind: NodeKind) => {
    const from = selected?.type === 'node' ? draft.nodes.find((n) => n.key === selected.key) : undefined
    if (from) return onAdd(kind, from.x + 290, from.y)
    const rect = box.current!.getBoundingClientRect()
    const at = flow.screenToFlowPosition({ x: rect.left + rect.width / 2 - 110, y: rect.top + rect.height / 2 - 50 })
    onAdd(kind, Math.round(at.x / 8) * 8, Math.round(at.y / 8) * 8)
  }
  return (
    <div className="pipe-palette" role="toolbar" aria-label="Add a node">
      {ADDABLE.map((kind) => {
        const { label, icon: Icon, tone } = KINDS[kind]
        return (
          <button key={kind} type="button" className="pipe-palette-item" onClick={() => add(kind)}>
            <span className={`flow-node-icon bx-tone-${tone}`}>
              <Icon aria-hidden />
            </span>
            {label}
          </button>
        )
      })}
      <Button size="sm" variant="ghost" icon={<LayoutGrid />} onClick={onTidy} disabled={draft.nodes.length < 2}>
        Tidy up
      </Button>
    </div>
  )
}
