// A native modal makes the rest of the document inert. Keep the shared
// notification region inside the most recently opened dialog.
function createRegion(className: string) {
  const region = document.createElement('div')
  region.className = className
  region.setAttribute('popover', 'manual')
  document.body.append(region)
  return region
}
export const toastRegion = createRegion('toast-region')
export const topToastRegion = createRegion('toast-region toast-region-top')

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
  for (const region of [toastRegion, topToastRegion]) {
    if (region.parentNode !== parent) parent.append(region)
    if (typeof region.showPopover !== 'function') {
      region.classList.toggle('toast-region-visible', !!region.childElementCount)
    } else if (region.childElementCount) {
      if (!region.matches(':popover-open')) region.showPopover()
    } else region.hidePopover()
  }
}
const observer = new MutationObserver(syncRegion)
observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['open'], childList: true })
