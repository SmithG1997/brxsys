import { Pill } from '@brxsys/ui-kit'
import { statusOf, type Vm } from './vm'

export function VmStatus({ vm }: { vm: Vm }) {
  const { label, tone } = statusOf(vm)
  return (
    <Pill tone={tone} dot>
      {label}
    </Pill>
  )
}
