import { api, ApiError, withRequestDeadline } from './api'
import type { DraftView } from './draft'

export const archiveTimeoutMs = 17 * 60 * 1000
const transferIdleMs = 35000
const preparationMs = 135000

// A connection can go silent without reporting an error. Bound inactivity separately
// from the total transfer time, including a writer that never settles after abort.
async function transfer<T>(signal: AbortSignal, initial: number,
  run: (deadline: AbortSignal, reset: (ms: number) => void) => Promise<T>) {
  signal.throwIfAborted()
  const controller = new AbortController()
  const cancel = () => controller.abort(signal.reason)
  let timer: number | undefined
  function reset(ms: number) {
    if (controller.signal.aborted) return
    clearTimeout(timer)
    timer = window.setTimeout(() => controller.abort(new ApiError(0, 'REQUEST_TIMEOUT')), ms)
  }
  signal.addEventListener('abort', cancel, { once: true })
  reset(initial)
  try {
    return await withRequestDeadline(deadline => run(deadline, reset), {
      signal: controller.signal, timeoutMs: archiveTimeoutMs,
    })
  } finally {
    clearTimeout(timer)
    signal.removeEventListener('abort', cancel)
  }
}

export interface SaveHandle {
  name?: string
  createWritable(): Promise<WritableStream<Uint8Array<ArrayBuffer>>>
}
export interface ArchiveJob {
  successMotion: 'relay' | 'tear' | 'seal'
  kind: 'export' | 'import'
  name: string
  summary: string
  stage: number
  bytes: number
  filesWritten?: number
  filesTotal?: number
  total: number
  state: 'running' | 'done' | 'download' | 'error' | 'cancelled'
  error: string
}

export async function exportZip(job: ArchiveJob, path: string, revision: number, handle: SaveHandle | undefined, signal: AbortSignal) {
  job.stage = 1
  const ticket = await api<{ path: string; size?: number; fileEnds?: number[] }>(
    path + '/exports', { revision, filename: job.name }, 'POST', { signal, timeoutMs: preparationMs })
  signal.throwIfAborted()
  const ends = ticket.fileEnds ?? []
  job.total = ticket.size ?? 0
  job.filesTotal = ends.length
  if (!handle) {
    // Native downloads are owned by the browser. We can only confirm handoff.
    const link = document.createElement('a')
    link.href = ticket.path
    link.download = job.name
    link.click()
    job.stage = 2
    job.state = 'download'
    return
  }
  await transfer(signal, transferIdleMs, async (deadline, reset) => {
    const response = await fetch(ticket.path, { signal: deadline })
    if (!response.ok || !response.body) throw new ApiError(response.status, 'EXPORT_FAILED')
    job.total = job.total || Number(response.headers.get('content-length')) || 0
    job.filesWritten = 0
    job.stage = 2
    reset(transferIdleMs)
    let destination
    try {
      destination = await handle.createWritable()
    } catch (failure) {
      void response.body.cancel().catch(() => {})
      throw failure
    }
    if (deadline.aborted) {
      await destination.abort(deadline.reason)
      throw deadline.reason
    }
    // Count acknowledged writes only. Closing the destination commits the ZIP.
    const writer = destination.getWriter()
    // pipeTo waits for pending sink writes before propagating cancellation.
    // Signal the file writer directly too, so a stalled write gets the abort.
    const abortWriter = () => { void writer.abort(deadline.reason).catch(() => {}) }
    deadline.addEventListener('abort', abortWriter, { once: true })
    let files = 0
    let bytes = 0
    let lastUpdate = 0
    const sink = new WritableStream<Uint8Array<ArrayBuffer>>({
      async write(chunk) {
        await writer.write(chunk)
        deadline.throwIfAborted()
        bytes += chunk.byteLength
        while (files < ends.length && ends[files] <= bytes) files++
        const now = performance.now()
        if (now - lastUpdate >= 80 || files !== job.filesWritten || bytes === job.total) {
          reset(transferIdleMs)
          job.bytes = bytes
          job.filesWritten = files
          lastUpdate = now
        }
      },
      async close() {
        deadline.throwIfAborted()
        if (job.total && bytes !== job.total) throw new Error('Incomplete archive')
        job.bytes = bytes
        reset(transferIdleMs)
        await writer.close()
      },
    })
    try {
      await response.body.pipeTo(sink, { signal: deadline })
    } catch (error) {
      if (!deadline.aborted) void writer.abort(error).catch(() => {})
      throw error
    } finally {
      deadline.removeEventListener('abort', abortWriter)
      writer.releaseLock()
    }
  })
  job.state = 'done'
}

export function importZip(file: File, job: ArchiveJob, signal: AbortSignal) {
  return transfer(signal, transferIdleMs, (deadline, reset) => upload(file, job, deadline, reset))
}

function upload(file: File, job: ArchiveJob, signal: AbortSignal, reset: (ms: number) => void) {
  // Fetch does not expose upload progress. Send the file directly without buffering it in JS.
  return new Promise<DraftView>((resolve, reject) => {
    signal.throwIfAborted()
    const request = new XMLHttpRequest()
    request.open('POST', '/api/v1/drafts/import')
    request.responseType = 'json'
    request.upload.onprogress = event => {
      if (event.loaded <= job.bytes) return
      reset(transferIdleMs)
      job.bytes = event.loaded
    }
    request.upload.onload = () => {
      reset(preparationMs)
      job.bytes = file.size
      job.stage = 1
    }
    request.onload = () => {
      if (request.status !== 201 || !request.response?.draftId) {
        reject(new ApiError(request.status, request.response?.error?.code ?? 'IMPORT_FAILED'))
      } else resolve(request.response)
    }
    request.onerror = () => reject(new ApiError(0, 'IMPORT_FAILED'))
    request.onabort = () => reject(signal.reason)
    const abort = () => request.abort()
    signal.addEventListener('abort', abort, { once: true })
    request.onloadend = () => signal.removeEventListener('abort', abort)
    try { request.send(file) }
    catch (failure) { signal.removeEventListener('abort', abort); reject(failure) }
  })
}
