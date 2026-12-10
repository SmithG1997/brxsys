import type { Approvals, Effort, ModelChoice, Provider, Session, Tier } from '../api'

const LAST_KEY = 'agent.last-model'

export const EFFORT_LABELS: Record<Effort, string> = {
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  xhigh: 'Extra high',
  max: 'Max',
}

export const APPROVALS_LABELS: Record<Approvals, string> = {
  normal: 'Normal',
  relaxed: 'Relaxed',
}

export const TIER_LABELS: Record<Tier, string> = {
  plan: 'Plan',
  implement: 'Implement',
}

/**
 * What to talk to, among what the providers offer now: the wanted choice when it's there (with
 * its effort if the model takes it, else the model's default), then the last one used, then the
 * first model. Null when there are no models.
 */
export function resolveChoice(providers: Provider[], wanted: Partial<ModelChoice> | null): ModelChoice | null {
  for (const candidate of [wanted, readLast()]) {
    const provider = providers.find((provider) => provider.id === candidate?.provider)
    const model = provider?.models.find((model) => model.id === candidate?.model)
    if (provider && model) return withEffort(provider.id, model, candidate?.effort ?? null)
  }
  const provider = providers[0]
  return provider?.models[0] ? withEffort(provider.id, provider.models[0], null) : null
}

export function withEffort(provider: string, model: Provider['models'][number], effort: Effort | null): ModelChoice {
  return {
    provider,
    model: model.id,
    effort: effort && model.efforts.includes(effort) ? effort : model.default_effort,
  }
}

/** A session's stored choice, if it has one. */
export function sessionChoice(session: Session | undefined): Partial<ModelChoice> | null {
  return session?.provider && session.model
    ? { provider: session.provider, model: session.model, effort: session.effort }
    : null
}

/** The choice for new sessions: the last one made, on this browser. */
export function rememberChoice(choice: ModelChoice) {
  try {
    localStorage.setItem(LAST_KEY, JSON.stringify(choice))
  } catch {
    // Only for this visit.
  }
}

function readLast(): Partial<ModelChoice> | null {
  try {
    return JSON.parse(localStorage.getItem(LAST_KEY) ?? 'null') as Partial<ModelChoice> | null
  } catch {
    return null
  }
}

export function sameChoice(a: ModelChoice | null, b: ModelChoice | null) {
  return a?.provider === b?.provider && a?.model === b?.model && a?.effort === b?.effort
}
