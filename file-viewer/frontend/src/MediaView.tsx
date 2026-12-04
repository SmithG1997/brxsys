import { FileAudio } from '@brxsys/ui-kit/icons'
import { useState } from 'react'
import type { ViewerFile } from './files'
import { streamUrl, useLoad } from './load'
import { LoadFailed, Loading, Problem } from './States'

/**
 * Video or audio in the browser's own player, streamed by the backend (`api/streams/<ticket>`):
 * the player asks for the ranges it needs, so it starts quickly and seeks without downloading the
 * whole file. Never fetched as a blob.
 */
export function MediaView({ file, kind }: { file: ViewerFile; kind: 'video' | 'audio' }) {
  const [ticket, retry] = useLoad(file.src, (signal) => streamUrl(file, signal))
  /** The stream URL the player failed on. */
  const [failed, setFailed] = useState<string | null>(null)

  if (ticket.status === 'loading') return <Loading />
  if (ticket.status === 'error') return <LoadFailed error={ticket.error} onRetry={retry} />
  const url = ticket.value
  if (failed === url) {
    return (
      <Problem
        title="Couldn't load the file"
        description="The browser can't play it, or it couldn't be fetched."
        onRetry={() => {
          setFailed(null)
          retry()
        }}
      />
    )
  }
  if (kind === 'audio') {
    return (
      <div className="fv-center fv-audio">
        <FileAudio className="fv-audio-icon" aria-hidden />
        <audio className="fv-audio-player" controls preload="metadata" src={url} onError={() => setFailed(url)}>
          {file.name}
        </audio>
      </div>
    )
  }
  return (
    <div className="fv-video">
      <video className="fv-video-player" controls playsInline preload="metadata" src={url} onError={() => setFailed(url)}>
        {file.name}
      </video>
    </div>
  )
}
