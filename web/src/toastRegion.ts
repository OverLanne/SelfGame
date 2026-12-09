// A native modal makes the rest of the document inert. Keep the shared
// notification region inside the most recently opened dialog.
export const toastRegion = document.createElement('div')
toastRegion.className = 'toast-region'
toastRegion.setAttribute('popover', 'manual')
document.body.append(toastRegion)

const dialogs: HTMLDialogElement[] = []
function syncRegion(records: MutationRecord[]) {
  for (const record of records) {
    const dialog = record.target
    if (record.type !== 'attributes' || !(dialog instanceof HTMLDialogElement)) continue
    const index = dialogs.indexOf(dialog)
    if (index >= 0) dialogs.splice(index, 1)
    if (dialog.open) dialogs.push(dialog)
  }
  const open = dialogs.filter(dialog => dialog.open && dialog.isConnected)
  dialogs.splice(0, dialogs.length, ...open)
  const parent = open[open.length - 1] ?? document.body
  if (toastRegion.parentNode !== parent) parent.append(toastRegion)
  if (typeof toastRegion.showPopover !== 'function') {
    toastRegion.classList.toggle('toast-region-visible', !!toastRegion.childElementCount)
    return
  }
  if (toastRegion.childElementCount) {
    if (!toastRegion.matches(':popover-open')) toastRegion.showPopover()
  } else toastRegion.hidePopover()
}
const observer = new MutationObserver(syncRegion)
observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['open'], childList: true })
