import { Button, cx, EmptyState, Field, IconButton, Input, Modal, Pill, Select, Textarea, useToast } from '@brxsys/ui-kit'
import { ArrowLeft, Bot, Check, Copy, ExternalLink, Monitor, Trash2, TriangleAlert, Unlink, Workflow } from '@brxsys/ui-kit/icons'
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react'
import { api, type BoardView, type Column, type NodeConfig, type ScriptsToPick } from './api'
import { TONES } from './BoardSettings'
import { PHONE_MEDIA, useMedia } from './media'
import { PipelineFlow, type Selection } from './PipelineFlow'
import {
  addNode,
  duplicateNode,
  edgeId,
  isStep,
  KINDS,
  nodeTitle,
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
  // A phone's screen is too small to drag nodes and links: there the graph is only looked at.
  const phone = useMedia(PHONE_MEDIA)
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
          <span className="task-back-board">{board.board.name}</span>
          <span className="task-back-sep">/</span>
          <strong>Automations</strong>
        </button>
        <div className="task-top-actions">
          {hasChanges && (
            <Pill className="task-top-wide" tone="peach" dot>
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
      </header>

      <div className="pipe-tabs" role="tablist" aria-label="Columns">
        {board.columns.map((c) => {
          const d = draftOf(c.id)
          const steps = d?.nodes.filter((n) => isStep(n.kind)).length ?? 0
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
            </button>
          )
        })}
      </div>

      {!saved || !current || !column ? (
        saved && <EmptyState icon={<Workflow />} title="No columns" description="Add a column in the board's settings first." />
      ) : (
        <>
          {phone && (
            <p className="pipe-phone-note" role="note">
              <Monitor aria-hidden />
              Editing the graph needs a larger screen. Drag and pinch to look around it; tap a node for its settings.
            </p>
          )}
          <PipelineFlow
            key={`${column.id}-${phone}`}
            readOnly={phone}
            draft={current}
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
  // The start has nothing to set; with nothing selected, there's no panel.
  if (!node || node.kind === 'start') return null
  return <NodeSettings key={node.key} {...props} node={node} />
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="pipe-section" aria-label={title}>
      <h3>{title}</h3>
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

/** A whole number in [min, max], or null. An empty field is not 0 (`Number('')` is). */
function parseWhole(text: string, min: number, max: number): number | null {
  if (!text.trim()) return null
  const n = Number(text)
  return Number.isInteger(n) && n >= min && n <= max ? n : null
}

/** A whole number field, kept while typing and set when it's in range. */
function NumberField({ label, value, min, max, onSet }: { label: string; value: number; min: number; max: number; onSet: (n: number) => void }) {
  const [text, setText] = useState(String(value))
  useEffect(() => setText(String(value)), [value])
  const valid = parseWhole(text, min, max) !== null
  return (
    <Field label={label} error={valid ? undefined : `A whole number from ${min} to ${max}.`}>
      <Input
        type="number"
        aria-label={label}
        min={min}
        max={max}
        value={text}
        invalid={!valid}
        onChange={(event) => {
          setText(event.target.value)
          const next = parseWhole(event.target.value, min, max)
          if (next !== null) onSet(next)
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

function NodeSettings({ draft, column, columns, onChange, onSelect, node }: ConfigProps & { node: DraftNode }) {
  const kind = KINDS[node.kind]
  const key = node.key
  const update = (changes: Partial<DraftNode>) => onChange((d) => updateNode(d, key, changes))
  const set = (changes: NodeConfig) => onChange((d) => updateNode(d, key, { config: { ...d.nodes.find((n) => n.key === key)!.config, ...changes } }))
  const config = node.config
  const step = isStep(node.kind)
  const Icon = step ? (STEP_ICONS[config.icon ?? (node.kind === 'script' ? 'terminal' : 'bot')] ?? kind.icon) : kind.icon
  const tone = step ? (config.color ?? kind.tone) : kind.tone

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
            placeholder={node.kind === 'script' ? config.script?.trim() || kind.label : kind.label}
            invalid={node.kind === 'agent' && !node.name.trim()}
            onChange={(event) => update({ name: event.target.value })}
          />
        )}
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

      {node.kind === 'agent' && (
        <div className="pipe-agent">
          <Section title="Prompt">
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
            <Look config={config} onSet={set} />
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
                  value={config.max_rounds ?? 3}
                  min={1}
                  max={20}
                  onSet={(max_rounds) => set({ max_rounds })}
                />
                <NumberField
                  label="Nudges"
                  value={config.max_nudges ?? 3}
                  min={0}
                  max={10}
                  onSet={(max_nudges) => set({ max_nudges })}
                />
              </div>
            </Section>
          </div>
        </div>
      )}

      {node.kind === 'script' && <ScriptSettings config={config} onSet={set} />}

      {node.kind === 'join' && <JoinSettings node={node} onSet={(mode) => set({ mode })} />}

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

/** A join: whether it waits for all the links coming in, or goes on at the first. */
function JoinSettings({ node, onSet }: { node: DraftNode; onSet: (mode: 'all' | 'any') => void }) {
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
    </div>
  )
}

/** A step's colour and icon. */
function Look({ config, onSet }: { config: NodeConfig; onSet: (changes: NodeConfig) => void }) {
  const set = onSet
  return (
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
  )
}

/** The scripts to pick from, loaded once per page. */
let scriptsToPick: Promise<ScriptsToPick> | null = null

function useScripts(): ScriptsToPick | null {
  const [scripts, setScripts] = useState<ScriptsToPick | null>(null)
  useEffect(() => {
    let current = true
    scriptsToPick ??= api.scripts().catch((err: unknown) => {
      scriptsToPick = null
      return { package: 'scripts', available: false, scripts: [], placeholders: [], error: err instanceof Error ? err.message : String(err) }
    })
    void scriptsToPick.then((s) => current && setScripts(s))
    return () => {
      current = false
    }
  }, [])
  return scripts
}

/** Params as the editor shows them: pretty JSON, `{}` when there are none. */
const paramsText = (params: NodeConfig['params']) => JSON.stringify(params ?? {}, null, 2)

/** What the params' strings may say, when the scripts list doesn't say. */
const PLACEHOLDERS = ['{task.id}', '{task.title}', '{board.id}', '{column.id}', '{run.id}', '{step.id}']

/** The most a script step's params may take, as JSON (`MAX_PARAMS` in the backend's pipelines.rs). */
const MAX_PARAMS = 20_000

/** JSON with the objects' keys sorted, to compare params whatever order the backend keeps them in. */
const canonical = (value: unknown): string =>
  JSON.stringify(value, (_, v: unknown) =>
    v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) : v,
  )

/** The params, if the text is a JSON object that isn't too big; else why not. */
function parseParams(text: string): Record<string, unknown> | string {
  if (!text.trim()) return {}
  let value: unknown
  try {
    value = JSON.parse(text)
  } catch (err) {
    return `Not JSON: ${err instanceof Error ? err.message : String(err)}`
  }
  if (!value || typeof value !== 'object' || Array.isArray(value)) return 'The params are a JSON object, like {"branch": "{task.id}"}.'
  // The backend counts the compact JSON's bytes.
  const size = new TextEncoder().encode(JSON.stringify(value)).length
  if (size > MAX_PARAMS) return `Too long: ${size.toLocaleString('en')} characters as JSON, at most ${MAX_PARAMS.toLocaleString('en')}.`
  return value as Record<string, unknown>
}

/** A script step: which script of the scripts package, its params, a timeout, and its look. */
function ScriptSettings({ config, onSet }: { config: NodeConfig; onSet: (changes: NodeConfig) => void }) {
  const scripts = useScripts()
  const [params, setParams] = useState(() => paramsText(config.params))
  const [timeout, setTimeoutText] = useState(config.timeout_s ? String(config.timeout_s) : '')
  const parsed = parseParams(params)
  // A change from elsewhere (another tab, the API) replaces the text, unless it already says that.
  const paramsJson = canonical(config.params ?? {})
  useEffect(() => {
    setParams((text) => {
      const current = parseParams(text)
      return typeof current !== 'string' && canonical(current) === paramsJson ? text : paramsText(JSON.parse(paramsJson) as NodeConfig['params'])
    })
  }, [paramsJson])
  useEffect(() => {
    setTimeoutText((text) => {
      const current = text.trim() ? parseWhole(text, 1, 3600) : null
      return current === (config.timeout_s ?? null) ? text : config.timeout_s ? String(config.timeout_s) : ''
    })
  }, [config.timeout_s])
  const timeoutValid = !timeout.trim() || parseWhole(timeout, 1, 3600) !== null
  const name = config.script ?? ''
  const picked = scripts?.scripts.find((s) => s.name === name)
  // Without the scripts package (or its list), the name is typed in.
  const listed = scripts?.available && !scripts.error
  const unlisted = scripts && !listed ? (scripts.error ? `Couldn't list the scripts (${scripts.error}); type the script's name.` : `The scripts package (${scripts.package}) isn't there; type the script's name.`) : undefined
  const scriptError = !name.trim()
    ? (unlisted ?? 'Pick the script the step runs.')
    : listed && !picked
      ? `There's no script “${name}” in the scripts package.`
      : picked?.error
        ? `The script is broken: ${picked.error}`
        : undefined
  const hint = picked?.description ?? unlisted
  const placeholders = scripts?.placeholders?.length ? scripts.placeholders : PLACEHOLDERS

  return (
    <div className="pipe-agent">
      <Section title="Script">
        <div className="pipe-fields pipe-fields--script">
          <Field label="Script" error={scripts ? scriptError : undefined} hint={scriptError ? undefined : hint}>
            {!scripts ? (
              // Still loading: a text field here would turn into the picker under the user's typing.
              <Select aria-label="Script" value="" disabled aria-busy>
                <option value="">Loading the scripts…</option>
              </Select>
            ) : listed ? (
              <Select aria-label="Script" value={name} aria-invalid={!!scriptError || undefined} onChange={(event) => onSet({ script: event.target.value })}>
                <option value="">Pick a script…</option>
                {name && !picked && <option value={name}>{name} (not found)</option>}
                {scripts.scripts.map((s) => (
                  <option key={s.name} value={s.name}>
                    {s.error ? `${s.name} (broken)` : s.name}
                  </option>
                ))}
              </Select>
            ) : (
              <Input aria-label="Script" maxLength={64} value={name} placeholder="e.g. deploy" invalid={!name.trim()} onChange={(event) => onSet({ script: event.target.value })} />
            )}
          </Field>
          <Field
            label="Timeout (seconds)"
            error={timeoutValid ? undefined : 'A whole number from 1 to 3600, or empty.'}
            hint={timeoutValid ? `Empty is the script's own${picked?.timeout_s ? ` (${picked.timeout_s} s)` : ''}.` : undefined}
          >
            <Input
              type="number"
              aria-label="Timeout (seconds)"
              min={1}
              max={3600}
              value={timeout}
              invalid={!timeoutValid}
              onChange={(event) => {
                const text = event.target.value
                setTimeoutText(text)
                if (!text.trim()) onSet({ timeout_s: null })
                else {
                  const n = parseWhole(text, 1, 3600)
                  if (n !== null) onSet({ timeout_s: n })
                }
              }}
            />
          </Field>
        </div>
        {scripts?.available && (
          <a className="pipe-script-link" href={`/pages/${scripts.package}/`} target="_top">
            <ExternalLink aria-hidden /> The scripts and their runs
          </a>
        )}
        <Field
          label="Params"
          error={typeof parsed === 'string' ? parsed : undefined}
          hint={typeof parsed === 'string' ? undefined : `A JSON object for the script. Its strings may say ${placeholders.join(', ')}.`}
        >
          <Textarea
            aria-label="Params"
            className="pipe-prompt pipe-params"
            rows={7}
            spellCheck={false}
            value={params}
            aria-invalid={typeof parsed === 'string' || undefined}
            onChange={(event) => {
              setParams(event.target.value)
              const next = parseParams(event.target.value)
              if (typeof next !== 'string') onSet({ params: next })
            }}
          />
        </Field>
      </Section>
      <div className="pipe-agent-side">
        <Look config={config} onSet={onSet} />
      </div>
    </div>
  )
}
