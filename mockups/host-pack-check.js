// The mock pack manifest mirrors the assets bundled with these screens.
const packMedia = [
  ['Фото', 'flower-poster.jpg', 'Природа · вопрос'],
  ['Фото', 'answer-flower.jpg', 'Природа · ответ'],
  ['Видео', 'question-flower.webm', 'Природа · вопрос и ответ'],
  ['Аудио', 'question-motif.wav', 'Музыка · вопрос и ответ']
]
let checkGeneration = 0, checkState = 'idle', checkedFiles = 0, failures = []
function resetCheck() {
  checkGeneration++
  checkState = 'idle'
  checkedFiles = 0
  failures = []
}
function probeMedia(kind, url) {
  return new Promise(resolve => {
    const item = kind === 'Фото' ? new Image() : document.createElement(kind === 'Аудио' ? 'audio' : 'video')
    const timer = setTimeout(() => finish('Истекло время загрузки'), 8000)
    function finish(message) {
      clearTimeout(timer)
      item.onerror = item.onload = item.onloadeddata = null
      if (item instanceof HTMLMediaElement) { item.removeAttribute('src'); item.load() }
      resolve(message)
    }
    item.onerror = () => finish('Файл недоступен или формат не читается')
    if (kind === 'Фото') item.onload = () => finish('')
    else { item.preload = 'auto'; item.onloadeddata = () => finish('') }
    item.src = url
  })
}
async function checkPack() {
  if (checkState === 'busy') return
  resetCheck()
  const generation = checkGeneration
  checkState = 'busy'
  paintCheck()
  for (const [kind, file, card] of packMedia) {
    const broken = new URLSearchParams(location.search).get('check') === 'error' && kind === 'Видео'
    const error = await probeMedia(kind, broken ? 'missing-demo.webm' : file)
    if (generation !== checkGeneration) return
    if (error) failures.push({kind,file,card,error})
    checkedFiles++
    paintCheck()
  }
  checkState = failures.length ? 'failed' : 'passed'
  paintCheck()
}
function paintCheck() {
  const node = document.querySelector('#packCheck')
  if (!node) return
  const caption = {idle:'Фото, видео и аудио вопросов и ответов',busy:'Проверяем вложения…',failed:'Замените файл в конструкторе и загрузите пак снова.',passed:'Все вложения доступны'}[checkState]
  node.innerHTML = '<div class="checkline"><div><h3>Быстрая проверка пака</h3><small>'+caption+'</small></div><button type="button" onclick="checkPack()" '+(checkState==='busy'?'disabled':'')+'>'+(checkState==='idle'?'Проверить':checkState==='busy'?checkedFiles+' / '+packMedia.length:'Повторить')+'</button></div>'+
    (checkState==='idle'?'':'<div class="checkmeter"><i style="width:'+100*checkedFiles/packMedia.length+'%"></i></div>')+
    failures.map(f=>'<div class="checkfail"><b>'+f.kind+' · '+f.file+'</b><span>'+f.card+' · '+f.error+'</span></div>').join('')+
    (checkState==='passed'?'<small class="checkok">✓ Проверено '+checkedFiles+' из '+packMedia.length+'</small>':'')
}
