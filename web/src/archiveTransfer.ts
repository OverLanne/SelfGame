import { abortReason, abortRequest, api, ApiError, throwIfAborted, withRequestDeadline } from './api'
import type { DraftView } from './draft'
import { diagnostic, pageId } from './diagnostics'

export const archiveTimeoutMs = 19 * 60 * 1000
const transferIdleMs = 35000
const preparationMs = 135000

// A connection can go silent without reporting an error. Bound inactivity separately
// from the total transfer time, including a writer that never settles after abort.
async function transfer<T>(signal: AbortSignal, initial: number,
  run: (deadline: AbortSignal, reset: (ms: number) => void) => Promise<T>) {
  throwIfAborted(signal)
  const controller = new AbortController()
  const cancel = () => abortRequest(controller, abortReason(signal))
  let timer: number | undefined
  function reset(ms: number) {
    if (controller.signal.aborted) return
    clearTimeout(timer)
    timer = window.setTimeout(() => abortRequest(controller, new ApiError(0, 'REQUEST_TIMEOUT')), ms)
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
  id: string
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

export type ExportMode = 'draft' | 'game'
export type MediaQuality = 'original' | 'compact'

export async function exportZip(job: ArchiveJob, path: string, revision: number, mode: ExportMode,
  quality: MediaQuality, handle: SaveHandle | undefined, signal: AbortSignal) {
  job.stage = 1
  diagnostic('archive.preparing', { operationId: job.id, revision, mode, quality })
  const ticket = await api<{ path: string; size?: number; fileEnds?: number[] }>(
    path + '/exports', { revision, filename: job.name, mode, quality }, 'POST',
    { signal, timeoutMs: preparationMs, operationId: job.id })
  throwIfAborted(signal)
  const ends = ticket.fileEnds ?? []
  job.total = ticket.size ?? 0
  job.filesTotal = ends.length
  diagnostic('archive.prepared', { operationId: job.id, bytes: job.total, files: ends.length })
  if (!handle) {
    // Native downloads are owned by the browser. We can only confirm handoff.
    const link = document.createElement('a')
    link.href = ticket.path
    link.download = job.name
    link.click()
    job.stage = 2
    job.state = 'download'
    diagnostic('archive.download_handoff', { operationId: job.id, bytes: job.total })
    return
  }
  await transfer(signal, transferIdleMs, async (deadline, reset) => {
    const response = await fetch(ticket.path, { signal: deadline, headers: { 'X-SelfGame-Operation': job.id, 'X-SelfGame-Page': pageId } })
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
      await destination.abort(abortReason(deadline))
      throw abortReason(deadline)
    }
    // Count acknowledged writes only. Closing the destination commits the ZIP.
    const writer = destination.getWriter()
    // pipeTo waits for pending sink writes before propagating cancellation.
    // Signal the file writer directly too, so a stalled write gets the abort.
    const abortWriter = () => { void writer.abort(abortReason(deadline)).catch(() => {}) }
    deadline.addEventListener('abort', abortWriter, { once: true })
    let files = 0
    let bytes = 0
    let lastUpdate = 0
    let reportedBytes = 0
    const sink = new WritableStream<Uint8Array<ArrayBuffer>>({
      async write(chunk) {
        await writer.write(chunk)
        throwIfAborted(deadline)
        bytes += chunk.byteLength
        if (bytes - reportedBytes >= 32 * 1024 * 1024) {
          reportedBytes = bytes
          diagnostic('archive.writing', { operationId: job.id, bytes, total: job.total })
        }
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
        throwIfAborted(deadline)
        if (job.total && bytes !== job.total) throw new Error('Incomplete archive')
        job.bytes = bytes
        diagnostic('archive.closing_file', { operationId: job.id, bytes })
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
  diagnostic('archive.saved', { operationId: job.id, bytes: job.bytes })
}

export function importZip(file: File, job: ArchiveJob, signal: AbortSignal) {
  return withRequestDeadline(deadline => upload(file, job, deadline), { signal, timeoutMs: archiveTimeoutMs })
}

type ImportStatus =
  | { state: 'receiving'; bytes: number }
  | { state: 'preparing'; stage: string }
  | { state: 'ready'; draft: DraftView }

function upload(file: File, job: ArchiveJob, signal: AbortSignal) {
  // Fetch does not expose upload progress. Send the file directly without buffering it in JS.
  return new Promise<DraftView>((resolve, reject) => {
    throwIfAborted(signal)
    const request = new XMLHttpRequest()
    request.open('POST', '/api/v1/drafts/import')
    request.setRequestHeader('X-SelfGame-Operation', job.id)
    request.setRequestHeader('X-SelfGame-Page', pageId)
    request.responseType = 'json'
    let reported = 0
    let serverBytes = 0
    let timer: number | undefined
    let checking = false
    let settled = false
    function cleanup() {
      settled = true
      clearTimeout(timer)
      signal.removeEventListener('abort', abort)
    }
    function fail(failure: unknown) {
      if (settled) return
      cleanup()
      reject(failure)
      request.abort()
    }
    function finish(draft: DraftView) {
      if (settled) return
      cleanup()
      resolve(draft)
      if (request.readyState !== XMLHttpRequest.DONE) request.abort()
    }
    function reset(ms: number) {
      if (settled) return
      clearTimeout(timer)
      timer = window.setTimeout(() => void consult(), ms)
    }
    async function consult() {
      if (checking || settled) return
      checking = true
      const before = job.bytes
      const stage = job.stage
      try {
        const result = await api<ImportStatus>('/drafts/import/' + job.id, undefined, 'GET',
          { signal, timeoutMs: 5000, operationId: job.id })
        if (settled) return
        if (result.state === 'ready') {
          diagnostic('archive.import_recovered', { operationId: job.id, stage: job.stage })
          finish(result.draft)
        } else if (result.state === 'preparing') {
          uploaded()
          diagnostic('archive.server_progress', { operationId: job.id, stage: result.stage })
          reset(5000)
        } else if (result.bytes > serverBytes || job.bytes > before || job.stage !== stage) {
          serverBytes = result.bytes
          job.bytes = Math.max(job.bytes, result.bytes)
          reset(job.stage === 0 ? transferIdleMs : 5000)
        } else fail(new ApiError(0, 'REQUEST_TIMEOUT'))
      } catch {
        if (job.bytes > before || job.stage !== stage) reset(job.stage === 0 ? transferIdleMs : 5000)
        else fail(signal.aborted ? abortReason(signal) : new ApiError(0, 'REQUEST_TIMEOUT'))
      } finally { checking = false }
    }
    function uploaded() {
      if (job.stage !== 0) return
      reset(preparationMs)
      job.bytes = file.size
      job.stage = 1
      diagnostic('archive.uploaded', { operationId: job.id, bytes: file.size })
    }
    request.upload.onprogress = event => {
      if (job.stage !== 0 || event.loaded <= job.bytes) return
      reset(transferIdleMs)
      job.bytes = event.loaded
      if (event.loaded - reported >= 32 * 1024 * 1024) {
        reported = event.loaded
        diagnostic('archive.uploading', { operationId: job.id, bytes: event.loaded, total: file.size })
      }
      if (event.loaded >= file.size) uploaded()
    }
    request.upload.onload = uploaded
    request.onload = () => {
      if (request.status !== 201 || !request.response?.draftId) {
        const code = request.response?.error?.code ?? 'IMPORT_FAILED'
        if (code === 'IMPORT_BUSY') { reset(1000); return }
        fail(new ApiError(request.status, code))
      } else finish(request.response)
    }
    request.onerror = () => void consult()
    request.onabort = () => fail(abortReason(signal))
    const abort = () => fail(abortReason(signal))
    signal.addEventListener('abort', abort, { once: true })
    reset(transferIdleMs)
    try { request.send(file) }
    catch (failure) { fail(failure) }
  })
}
