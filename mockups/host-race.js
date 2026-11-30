// Times are local stand-ins for the authoritative server receipt timestamps.
let raceEpoch = 0, lastRace = null
function resetRace() { raceEpoch++; lastRace = null }
function receiveSignal(i, epoch = raceEpoch, at = performance.now()) {
  if (epoch !== raceEpoch || paused || attempts.has(i) || !names[i] || exclusive >= 0) return
  if (phase === 'buzzing') {
    lastRace = {epoch, start:at, entries:[[i,0]], locked:new Set([i]), closed:false}
    speaker=i; verdict=null; phase='answering'; setClock(answer); render()
    const race = lastRace
    setTimeout(() => {
      race.closed = true
      if (lastRace === race && ['answering','review'].includes(phase)) render()
    }, 500)
  } else if (['answering','review'].includes(phase) && lastRace?.epoch === epoch && !lastRace.closed && !lastRace.locked.has(i) &&
             at >= lastRace.start && at-lastRace.start <= 500 && !lastRace.entries.some(([id])=>id===i)) {
    lastRace.entries.push([i,at-lastRace.start])
    render()
  }
}
function acknowledgeLock(i, epoch) {
  if (!lastRace || epoch !== lastRace.epoch || !names[i]) return
  lastRace.locked.add(i)
  if (lastRace.locked.size === names.length) lastRace.closed = true
}
function racePanel(){
  if (!lastRace || !['answering','review'].includes(phase)) return ''
  const entries=lastRace.entries
  const absent=names.filter((_,i)=>!entries.some(([id])=>id===i)&&!attempts.has(i))
  return '<section class="signalList"><div class="signalHead"><h3>Порядок сигналов</h3><small>По времени получения</small></div>'+
    entries.map(([i,ms],rank)=>'<div class="signalRow"><small>'+String(rank+1).padStart(2,'0')+'</small><b>'+esc(names[i])+'</b><span>'+(rank?'+'+(ms/1000).toLocaleString('ru-RU',{minimumFractionDigits:3,maximumFractionDigits:3})+' с':'Первый сигнал')+'</span></div>').join('')+
    (absent.length?'<small>'+(lastRace.closed?'Без сигнала':'Ожидаем подтверждения блокировки')+' · '+absent.map(esc).join(', ')+'</small>':'')+'</section>'
}
