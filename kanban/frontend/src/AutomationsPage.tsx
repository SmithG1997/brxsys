import { Button, cx, EmptyState, Field, IconButton, Input, Modal, Pill, Select, Textarea, Toggle, useToast } from '@brxsys/ui-kit'
import { ArrowLeft, Bot, Check, Copy, Trash2, TriangleAlert, Unlink, Workflow } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { api, type BoardView, type Column, type NodeConfig } from './api'
import { TONES } from './BoardSettings'
import { PipelineFlow, type Selection } from './PipelineFlow'
import {
  addNode,
  duplicateNode,
  edgeId,
  KINDS,
  nodeTitle,
  outputs,
  portLabel,
  removeEdge,
  removeNode,
  sameDraft,
  STEP_ICONS,
  tidy,
  toDraft,
  updateNode,
  type Draft,
  type DraftNode,
} from './pipeline'

type Props = {
  board: BoardView
  /** The column whose pipeline is shown; the first one when null. */
  columnId: number | null
  /** Bumped when someone saved a pipeline of this board, to load them again. */
  version: number
  onColumn: (column: number) => void
  onBack: () => void
}

type Change = (update: (draft: Draft) => Draft) => void

/**
 * Each column's pipeline: the board's columns as tabs on top, the column's nodes in a freeform
 * node editor, and the selected node's settings below. Changes are drafts per column until saved;
 * Save saves every column with changes.
 */
export function AutomationsPage({ board, columnId, version, onColumn, onBack }: Props) {
  const toast = useToast()
  const [saved, setSaved] = useState<Map<number, Draft> | null>(null)
  const [drafts, setDrafts] = useState<Map<number, Draft>>(new Map())
  const [selected, setSelected] = useState<Selection>(null)
  const [saving, setSaving] = useState(false)
  const [leaving, setLeaving] = useState(false)
  const fail = useCallback((err: unknown) => toast({ tone: 'rose', message: err instanceof Error ? err.message : String(err) }), [toast])
  const problem = useCallback((message: string) => toast({ tone: 'rose', message }), [toast])

  const boardId = board.board.id
  useEffect(() => {
    let current = true
    api
      .pipelines(boardId)
      .then((pipelines) => current && setSaved(new Map(pipelines.map((p) => [p.column_id, toDraft(p)]))))
      .catch((err: unknown) => current && fail(err))
    return () => {
      current = false
    }
  }, [boardId, version, fail])

  // Drafts that match what's saved are dropped, so someone else's save shows up where there are
  // no changes here.
  useEffect(() => {
    if (!saved) return
    setDrafts((current) => {
      const next = new Map([...current].filter(([id, draft]) => saved.has(id) && !sameDraft(draft, saved.get(id)!)))
      return next.size === current.size ? current : next
    })
  }, [saved])

  const column = board.columns.find((c) => c.id === columnId) ?? board.columns[0]
  const draftOf = (id: number) => drafts.get(id) ?? saved?.get(id)
  const current = column && draftOf(column.id)
  const dirty = [...drafts.keys()]

  const change: Change = (update) => {
    if (!column || !saved) return
    const id = column.id
    setDrafts((all) => {
      const base = all.get(id) ?? saved.get(id)
      if (!base) return all
      const next = update(base)
      if (next === base) return all
      const copy = new Map(all)
      if (sameDraft(next, saved.get(id)!)) copy.delete(id)
      else copy.set(id, next)
      return copy
    })
  }

  // A selection that's gone (deleted, discarded, another column) goes too.
  useEffect(() => {
    if (!selected) return
    const there =
      selected.type === 'node' ? current?.nodes.some((n) => n.key === selected.key) : current?.edges.some((e) => edgeId(e) === selected.id)
    if (!there) setSelected(null)
  }, [current, selected])

  const save = async () => {
    setSaving(true)
    try {
      const sent = new Map(dirty.map((id) => [id, drafts.get(id)!]))
      const results = await Promise.all([...sent].map(([id, draft]) => api.savePipeline(id, draft).then((p) => [id, p] as const)))
      // New nodes got ids, which are their keys from now on. They're saved in the order sent
      // after the kept ones, so the one selected is found by its place among the new ones.
      const result = results.find(([id]) => id === column.id)?.[1]
      const draft = sent.get(column.id)
      let next: Selection = selected?.type === 'node' ? selected : null
      if (next && result && draft) {
        const key = next.key
        const added = draft.nodes.filter((n) => n.id === null)
        const index = added.findIndex((n) => n.key === key)
        if (index >= 0) next = { type: 'node', key: String(result.nodes[result.nodes.length - added.length + index].id) }
      }
      setSaved((all) => {
        const copy = new Map(all)
        for (const [id, pipeline] of results) copy.set(id, toDraft(pipeline))
        return copy
      })
      setDrafts(new Map())
      setSelected(next)
      toast({ tone: 'green', message: results.length === 1 ? 'Pipeline saved' : `${results.length} pipelines saved` })
    } catch (err) {
      fail(err)
    } finally {
      setSaving(false)
    }
  }

  // Leaving the page with changes asks first; the browser asks too when the page itself goes.
  const hasChanges = dirty.length > 0
  const changesRef = useRef(hasChanges)
  changesRef.current = hasChanges
  useEffect(() => {
    const onUnload = (event: BeforeUnloadEvent) => changesRef.current && event.preventDefault()
    window.addEventListener('beforeunload', onUnload)
    return () => window.removeEventListener('beforeunload', onUnload)
  }, [])

  return (
    <div className="task-page automations">
      <div className="task-top">
        <button type="button" className="task-back" onClick={() => (hasChanges ? setLeaving(true) : onBack())}>
          <ArrowLeft aria-hidden />
          <span>{board.board.name}</span>
          <span className="task-back-sep">/</span>
          <strong>Automations</strong>
        </button>
        <div className="task-top-actions">
          {hasChanges && (
            <Pill tone="peach" dot>
              Unsaved changes
            </Pill>
          )}
          <Button variant="ghost" disabled={!hasChanges || saving} onClick={() => setDrafts(new Map())}>
            Discard
          </Button>
          <Button variant="primary" icon={<Check />} disabled={!hasChanges || saving} onClick={() => void save()}>
            Save
          </Button>
        </div>
      </div>

      <header className="automations-head">
        <h1>Automations</h1>
        <p>
          Each column has a pipeline. When a task enters the column, a run starts at “Task enters” and follows the links: agent steps, and the ends that
          move the task on or flag it. Link an output to several nodes to run them at once, also back to an earlier step for feedback. Several links
          into one node meet in a join, which goes on when all of them have finished, or one. Pipelines are
          only set up here for now: nothing runs them yet.
        </p>
      </header>

      <div className="pipe-tabs" role="tablist" aria-label="Columns">
        {board.columns.map((c) => {
          const d = draftOf(c.id)
          const steps = d?.nodes.filter((n) => n.kind === 'agent').length ?? 0
          const moves = (d?.nodes ?? [])
            .filter((n) => n.kind === 'move')
            .map((n) => board.columns.find((x) => x.id === n.target_column_id)?.name)
            .filter(Boolean)
          const status = !d ? '' : !d.enabled ? 'Paused' : !steps ? 'Tasks wait for you' : moves.length ? `Then to ${[...new Set(moves)].join(', ')}` : 'Runs its steps'
          return (
            <button
              key={c.id}
              type="button"
              role="tab"
              aria-selected={c.id === column?.id}
              className={cx('pipe-tab', c.id === column?.id && 'pipe-tab--on')}
              onClick={() => {
                onColumn(c.id)
                setSelected(null)
              }}
            >
              <span className="pipe-tab-name">
                {c.name}
                {drafts.has(c.id) && <span className="pipe-tab-dirty" title="Unsaved changes" aria-label="Unsaved changes" />}
              </span>
              <span className="pipe-tab-count">{steps ? `${steps} ${steps === 1 ? 'step' : 'steps'}` : 'No steps'}</span>
              <span className={cx('pipe-tab-status', d && !d.enabled && 'pipe-tab-status--paused')}>{status}</span>
            </button>
          )
        })}
      </div>

      {!saved || !current || !column ? (
        saved && <EmptyState icon={<Workflow />} title="No columns" description="Add a column in the board's settings first." />
      ) : (
        <>
          <PipelineFlow
            key={column.id}
            draft={current}
            column={column}
            columns={board.columns}
            selected={selected}
            onSelect={setSelected}
            onChange={change}
            onAdd={(kind, x, y) => {
              const [next, key] = addNode(current, kind, x, y)
              change(() => next)
              setSelected({ type: 'node', key })
            }}
            onTidy={() => change(tidy)}
            onProblem={problem}
          />
          <Configurator draft={current} selected={selected} column={column} columns={board.columns} onChange={change} onSelect={setSelected} />
        </>
      )}

      <Modal
        open={leaving}
        onClose={() => setLeaving(false)}
        icon={<TriangleAlert />}
        tone="peach"
        title="Leave without saving?"
        description="The changes to the pipelines aren't saved yet."
        actions={
          <>
            <Button variant="ghost" onClick={() => setLeaving(false)}>
              Stay
            </Button>
            <Button
              variant="danger"
              onClick={() => {
                setLeaving(false)
                setDrafts(new Map())
                onBack()
              }}
            >
              Discard and leave
            </Button>
          </>
        }
      />
    </div>
  )
}

type ConfigProps = {
  draft: Draft
  column: Column
  columns: Column[]
  onChange: Change
  onSelect: (selection: Selection) => void
}

/** The bottom of the page: the settings of what's selected on the canvas. */
function Configurator({ selected, ...props }: ConfigProps & { selected: Selection }) {
  const { draft } = props
  if (selected?.type === 'edge') {
    const edge = draft.edges.find((e) => edgeId(e) === selected.id)
    if (edge) return <LinkSettings {...props} id={selected.id} />
  }
  const node = selected?.type === 'node' ? draft.nodes.find((n) => n.key === selected.key) : undefined
  if (!node) return <PipelineSettings {...props} />
  return <NodeSettings key={node.key} {...props} node={node} />
}

function Section({ title, hint, children }: { title: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <section className="pipe-section" aria-label={title}>
      <h3>{title}</h3>
      {hint && <p>{hint}</p>}
      {children}
    </section>
  )
}

function Head({ icon, tone, children }: { icon: ReactNode; tone: string; children: ReactNode }) {
  return (
    <div className="pipe-panel-head">
      <span className={`pipe-panel-icon bx-tone-${tone}`}>{icon}</span>
      {children}
    </div>
  )
}

function RunsToggle({ draft, column, onChange }: Pick<ConfigProps, 'draft' | 'column' | 'onChange'>) {
  return (
    <Toggle
      label={`Runs when a task enters ${column.name}`}
      description="Off keeps the pipeline, but tasks entering the column don't start it."
      checked={draft.enabled}
      onChange={(event) => {
        const enabled = event.target.checked
        onChange((d) => ({ ...d, enabled }))
      }}
    />
  )
}

/** Nothing selected: the pipeline as a whole, and what each kind of node does. */
function PipelineSettings({ draft, column, onChange }: ConfigProps) {
  return (
    <div className="pipe-panel">
      <Head icon={<Workflow aria-hidden />} tone="accent">
        <div>
          <h2>Pipeline of {column.name}</h2>
          <p>Select a node or a link to set it up. Add nodes from the bar on the canvas.</p>
        </div>
      </Head>
      <RunsToggle draft={draft} column={column} onChange={onChange} />
      <ul className="pipe-kinds">
        {Object.entries(KINDS).map(([kind, { label, icon: Icon, tone, hint }]) => (
          <li key={kind}>
            <span className={`flow-node-icon bx-tone-${tone}`}>
              <Icon aria-hidden />
            </span>
            <div>
              <strong>{label}</strong>
              <span>{hint}</span>
            </div>
          </li>
        ))}
      </ul>
    </div>
  )
}

function LinkSettings({ draft, columns, onChange, onSelect, id }: ConfigProps & { id: string }) {
  const edge = draft.edges.find((e) => edgeId(e) === id)!
  const from = draft.nodes.find((n) => n.key === edge.from)!
  const to = draft.nodes.find((n) => n.key === edge.to)!
  return (
    <div className="pipe-panel">
      <Head icon={<Unlink aria-hidden />} tone="neutral">
        <div>
          <h2>Link</h2>
          <p>
            From <strong>{nodeTitle(from, columns)}</strong> ({portLabel(edge.port)}) to <strong>{nodeTitle(to, columns)}</strong>.
          </p>
        </div>
        <span className="spacer" />
        <Button
          variant="soft-danger"
          icon={<Trash2 />}
          onClick={() => {
            onChange((d) => removeEdge(d, id))
            onSelect(null)
          }}
        >
          Remove link
        </Button>
      </Head>
    </div>
  )
}

/** A whole number field, kept while typing and set when it's in range. */
function NumberField({ label, hint, value, min, max, onSet }: { label: string; hint: string; value: number; min: number; max: number; onSet: (n: number) => void }) {
  const [text, setText] = useState(String(value))
  useEffect(() => setText(String(value)), [value])
  const n = Number(text)
  const valid = Number.isInteger(n) && n >= min && n <= max
  return (
    <Field label={label} hint={hint} error={valid ? undefined : `A whole number from ${min} to ${max}.`}>
      <Input
        type="number"
        aria-label={label}
        min={min}
        max={max}
        value={text}
        invalid={!valid}
        onChange={(event) => {
          setText(event.target.value)
          const next = Number(event.target.value)
          if (Number.isInteger(next) && next >= min && next <= max) onSet(next)
        }}
        onBlur={() => setText(String(value))}
      />
    </Field>
  )
}

function Segmented<T extends string>({ label, value, options, onSet }: { label: string; value: T; options: [T, string][]; onSet: (value: T) => void }) {
  return (
    // Not a Field: a <label> would label (and click) the first of the buttons.
    <div className="bx-field">
      <span className="bx-field-label">{label}</span>
      <div className="segmented" role="radiogroup" aria-label={label}>
        {options.map(([option, text]) => (
          <button key={option} type="button" role="radio" aria-checked={value === option} onClick={() => onSet(option)}>
            {text}
          </button>
        ))}
      </div>
    </div>
  )
}

const OUTPUT_HINTS: Record<string, string> = {
  success: 'With no links, this branch of the run is done.',
  question: 'With no links, the agent asks on the task and waits for the answer.',
  failure: 'Link it to a step that fixes things for feedback. With no links, the task is flagged.',
}

function NodeSettings({ draft, column, columns, onChange, onSelect, node }: ConfigProps & { node: DraftNode }) {
  const kind = KINDS[node.kind]
  const key = node.key
  const update = (changes: Partial<DraftNode>) => onChange((d) => updateNode(d, key, changes))
  const set = (changes: NodeConfig) => onChange((d) => updateNode(d, key, { config: { ...d.nodes.find((n) => n.key === key)!.config, ...changes } }))
  const config = node.config
  const Icon = node.kind === 'agent' ? (STEP_ICONS[config.icon ?? 'bot'] ?? Bot) : kind.icon
  const tone = node.kind === 'agent' ? (config.color ?? 'accent') : kind.tone

  return (
    <div className={`pipe-panel pipe-panel--${node.kind}`}>
      <Head icon={<Icon aria-hidden />} tone={tone}>
        {node.kind === 'start' || node.kind === 'move' || node.kind === 'join' ? (
          <h2>{nodeTitle(node, columns)}</h2>
        ) : (
          <Input
            aria-label="Name"
            shellClassName="pipe-name"
            value={node.name}
            maxLength={60}
            placeholder={kind.label}
            invalid={node.kind === 'agent' && !node.name.trim()}
            onChange={(event) => update({ name: event.target.value })}
          />
        )}
        <Pill tone="neutral">{kind.label}</Pill>
        <span className="spacer" />
        {node.kind !== 'start' && (
          <>
            <IconButton
              variant="ghost"
              label="Duplicate"
              hidden={node.kind === 'join'}
              icon={<Copy />}
              disabled={draft.nodes.length >= 50}
              onClick={() => {
                const [next, copy] = duplicateNode(draft, key)
                onChange(() => next)
                onSelect({ type: 'node', key: copy })
              }}
            />
            <IconButton
              variant="ghost"
              label="Delete"
              icon={<Trash2 />}
              onClick={() => {
                onChange((d) => removeNode(d, key))
                onSelect(null)
              }}
            />
          </>
        )}
      </Head>
      <p className="pipe-kind-hint">{kind.hint}</p>

      {node.kind === 'start' && <RunsToggle draft={draft} column={column} onChange={onChange} />}

      {node.kind === 'agent' && (
        <div className="pipe-agent">
          <Section title="Prompt" hint="What this step’s agent should do. Its first message is a link to the task, then this.">
            <Textarea
              aria-label="Prompt"
              className="pipe-prompt"
              rows={11}
              value={config.prompt ?? ''}
              placeholder="e.g. Implement the task on a branch named after it, then commit."
              onChange={(event) => set({ prompt: event.target.value })}
            />
          </Section>
          <div className="pipe-agent-side">
            <Section title="Look">
              <div className="pipe-look">
                <div className="swatches" role="radiogroup" aria-label="Colour">
                  {TONES.map((t) => (
                    <button
                      key={t}
                      type="button"
                      role="radio"
                      aria-checked={config.color === t}
                      aria-label={t}
                      className={cx('swatch', `bx-tone-${t}`, config.color === t && 'swatch--on')}
                      onClick={() => set({ color: t })}
                    />
                  ))}
                </div>
                <div className="pipe-icons" role="radiogroup" aria-label="Icon">
                  {Object.entries(STEP_ICONS).map(([id, I]) => (
                    <button
                      key={id}
                      type="button"
                      role="radio"
                      aria-checked={config.icon === id}
                      aria-label={id}
                      className={cx('pipe-icon-pick', config.icon === id && 'pipe-icon-pick--on')}
                      onClick={() => set({ icon: id })}
                    >
                      <I aria-hidden />
                    </button>
                  ))}
                </div>
              </div>
            </Section>
            <Section title="Agent">
              <div className="pipe-fields">
                <Field label="Model">
                  <Input icon={<Bot />} placeholder="The agent’s default" maxLength={100} value={config.model ?? ''} onChange={(event) => set({ model: event.target.value })} />
                </Field>
                <Segmented
                  label="Tool calls"
                  value={config.approvals ?? 'relaxed'}
                  options={[
                    ['ask', 'Ask me'],
                    ['relaxed', 'Relaxed'],
                  ]}
                  onSet={(approvals) => set({ approvals })}
                />
                <NumberField
                  label="Rounds"
                  hint="How often it may run in one run, e.g. round a feedback loop. One more flags the task."
                  value={config.max_rounds ?? 3}
                  min={1}
                  max={20}
                  onSet={(max_rounds) => set({ max_rounds })}
                />
              </div>
            </Section>
            <Section title="Outputs" hint="Link them on the canvas.">
              <ul className="pipe-outputs">
                {outputs(node).map((port) => (
                  <li key={port} className={`flow-port--${port === 'success' ? 'green' : port === 'question' ? 'peach' : 'rose'}`}>
                    <strong>{portLabel(port)}</strong>
                    <span>{OUTPUT_HINTS[port]}</span>
                  </li>
                ))}
              </ul>
            </Section>
          </div>
        </div>
      )}

      {node.kind === 'join' && <JoinSettings draft={draft} columns={columns} node={node} onSet={(mode) => set({ mode })} />}

      {node.kind === 'move' && (
        <div className="pipe-fields pipe-fields--narrow">
          <Field label="Column" error={node.target_column_id === null ? 'Pick the column the task moves to.' : undefined}>
            <Select
              aria-label="Column"
              value={node.target_column_id ?? ''}
              onChange={(event) => update({ target_column_id: event.target.value ? Number(event.target.value) : null })}
            >
              <option value="">Pick a column…</option>
              {columns
                .filter((c) => c.id !== column.id)
                .map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.name}
                  </option>
                ))}
            </Select>
          </Field>
          <Segmented
            label="The run ends as"
            value={config.outcome ?? 'success'}
            options={[
              ['success', 'Succeeded'],
              ['failure', 'Failed'],
            ]}
            onSet={(outcome) => set({ outcome })}
          />
        </div>
      )}
    </div>
  )
}

/** A join: which links meet in it, and whether it waits for all of them or goes on at the first. */
function JoinSettings({ draft, columns, node, onSet }: { draft: Draft; columns: Column[]; node: DraftNode; onSet: (mode: 'all' | 'any') => void }) {
  const title = (key: string) => {
    const other = draft.nodes.find((n) => n.key === key)
    return other ? nodeTitle(other, columns) : '?'
  }
  const incoming = draft.edges.filter((e) => e.to === node.key)
  const out = draft.edges.filter((e) => e.from === node.key)
  return (
    <div className="pipe-join">
      <Segmented
        label="Goes on when"
        value={node.config.mode ?? 'all'}
        options={[
          ['all', 'All of them have finished'],
          ['any', 'One of them has finished'],
        ]}
        onSet={onSet}
      />
      <Section title="Links coming in" hint="Draw another link into the same node, or onto this circle, to add one. Removing all but one takes the join away.">
        <ul className="pipe-outputs">
          {incoming.map((e) => (
            <li key={edgeId(e)} className="flow-port--neutral">
              <strong>{title(e.from)}</strong>
              <span>{portLabel(e.port)}</span>
            </li>
          ))}
        </ul>
      </Section>
      <Section title="Then">
        <p className="pipe-kind-hint">{out.length ? out.map((e) => title(e.to)).join(', ') : 'Nothing yet: link its output to a node.'}</p>
      </Section>
    </div>
  )
}
