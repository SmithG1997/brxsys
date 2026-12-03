import { Button, DescriptionList, IconCircle, formatBytes } from '@brxsys/ui-kit'
import { Download, File } from '@brxsys/ui-kit/icons'
import type { ViewerFile } from './files'

/** A file the viewer doesn't show: what it is, and Download. */
export function OtherView({
  file,
  onDownload,
  downloading = false,
  note,
}: {
  file: ViewerFile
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
            { label: 'Size', value: file.size !== undefined ? formatBytes(file.size) : 'Unknown' },
          ]}
        />
        <Button variant="primary" icon={<Download />} loading={downloading} onClick={() => void onDownload()}>
          Download
        </Button>
      </div>
    </div>
  )
}
