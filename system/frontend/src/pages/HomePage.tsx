import { BrandMark, IconCircle } from '@brxsys/ui-kit'
import { ArrowRight, Box, Pin, type LucideIcon } from '@brxsys/ui-kit/icons'
import { Redirect } from '../components/Redirect'
import { usePages } from '../package-pages/PagesContext'
import { registeredPageRoute } from '../package-pages/routes'
import { navigate } from '../router'

const STEPS: { to: string; Icon: LucideIcon; title: string; text: string }[] = [
  { to: '/settings/packages', Icon: Box, title: 'Install packages', text: 'Bring in the apps you want.' },
  { to: '/settings/pages', Icon: Pin, title: 'Pin pages', text: 'Keep them one click away.' },
]

/** Opens the first pinned page; with nothing pinned, a short welcome pointing to where pages come from. */
export function HomePage() {
  const { pages, error } = usePages()
  if (pages === null && !error) {
    return (
      <div className="settings-loading">
        <span className="bx-spinner" aria-label="Loading" />
      </div>
    )
  }

  const first = pages?.find((page) => page.pinned)
  if (first) return <Redirect to={registeredPageRoute(first)} />

  return (
    <div className="home">
      <div className="home-intro">
        <BrandMark size={48} />
        <h1 className="bx-h1">Make it yours</h1>
        <p className="bx-lead">Two steps to your own little corner.</p>
      </div>
      <div className="home-steps">
        {STEPS.map(({ to, Icon, title, text }, index) => (
          <button
            key={to}
            type="button"
            className="bx-card bx-card--interactive home-step"
            onClick={() => navigate(to)}
          >
            <IconCircle tone="accent" size={44}>
              <Icon />
            </IconCircle>
            <span className="home-step-text">
              <span className="home-step-number">Step {index + 1}</span>
              <span className="home-step-title">{title}</span>
              <span className="home-step-description">{text}</span>
            </span>
            <ArrowRight className="home-step-arrow" />
          </button>
        ))}
      </div>
    </div>
  )
}
