import { Button, DescriptionList, IconCircle, formatBytes } from '@brxsys/ui-kit'
import { Download, File } from '@brxsys/ui-kit/icons'
import type { ViewerFile } from './files'

/** A file the viewer doesn't show: what it is, and Download. */
export function OtherView({
  file,
  size,
  onDownload,
  downloading = false,
  note,
}: {
  file: ViewerFile
  /** Bytes, when known. */
  size: number | null
  onDownload: () => Promise<void>
  downloading?: boolean
  note?: string
}) {
  return (
    <div className="fv-center">
      <div className="fv-other">
        <IconCircle tone="accent" size={56}>
          <File />
        </IconCircle>
        <span className="fv-other-name">{file.name}</span>
        {note && <span className="fv-muted">{note}</span>}
        <DescriptionList
          items={[
            { label: 'Type', value: file.contentType || 'Unknown' },
            { label: 'Size', value: size !== null ? formatBytes(size) : 'Unknown' },
          ]}
        />
        <Button variant="primary" icon={<Download />} loading={downloading} onClick={() => void onDownload()}>
          Download
        </Button>
      </div>
    </div>
  )
}
