const backdropPresses = new WeakSet<HTMLDialogElement>()

function onBackdrop(event: MouseEvent, dialog: HTMLDialogElement) {
  const { left, right, top, bottom } = dialog.getBoundingClientRect()
  return event.target === dialog &&
    (event.clientX < left || event.clientX > right || event.clientY < top || event.clientY > bottom)
}

export function trackBackdropPress(event: PointerEvent) {
  const dialog = event.currentTarget as HTMLDialogElement
  if (onBackdrop(event, dialog)) backdropPresses.add(dialog)
  else backdropPresses.delete(dialog)
}

export function closeOnBackdrop(event: MouseEvent, dismiss?: () => void) {
  const dialog = event.currentTarget as HTMLDialogElement
  if (backdropPresses.delete(dialog) && onBackdrop(event, dialog)) {
    if (dismiss) dismiss()
    else dialog.close()
  }
}
