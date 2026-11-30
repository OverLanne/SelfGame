// Special event previews share the host board's clock, roster and judging panel.
const eventLayout = Number(params.get('layout')) || (params.get('event')==='cat'?2:1)
let bids = [], limits = [], nominee = -1, exclusive = -1, wager = 0, giver = -1
const nominal = () => (cell % 5 + 1) * (round + 1) * 100
const nextBid = () => bids.length ? bids[bids.length - 1].amount + 1 : nominal()
function canBid(i) {
 return phase === 'auction' && !paused && bids.at(-1)?.i !== i && limits[i] >= nextBid()
}
function bid(i,amount) {
 sync()
 if (!canBid(i)||remaining<=0||!Number.isSafeInteger(amount)||amount<nextBid()||amount>limits[i]) return
 bids.push({i, amount})
 render()
}
function chooseNominee(i) {
 if (phase !== 'cat' || paused || i === giver || !names[i]) return
 nominee = i
 render()
}
function confirmEvent() {
 if (paused || !['cat','auction'].includes(phase)) return
 if (phase === 'cat' && nominee < 0) return
 const winner = bids.at(-1)
 exclusive = phase === 'cat' ? nominee : winner?.i ?? -1
 wager = phase === 'auction' && winner ? winner.amount : nominal()
 if (exclusive >= 0) record(phase === 'cat' ? 'Кот в мешке' : 'Аукцион', names[exclusive], String(wager))
 phase = 'reading'
 revealed = true
 setClock(read)
 render()
}
function eventDemo(kind) {
 const initial = [800,900,700,600,500,400,300,200]
 names.forEach((_,i) => scores[i] = initial[i])
 cell = 7
 phase = kind
 giver = chooser
 limits = scores.map(n => Math.max(n, nominal()))
 if (kind === 'auction') {
  setClock(buzz)
  if (names.length > 2 && !params.has('empty')) {bid(0,300);bid(2,400);bid(1,500)}
 } else if (names.length === 1) {phase='board';pick(cell);return}
 else if (!params.has('empty')) nominee = (giver + 1) % names.length
 render()
}
function eventView(){
 const auction = phase === 'auction', last = bids.at(-1)
 const title = auction ? 'Аукцион' : 'Кот в мешке'
 const menu = (auction ? names.map((n,i)=>canBid(i)?'<option value="'+i+'">'+esc(n)+'</option>':'') : []).join('')
 const bidder=names.findIndex((_,i)=>canBid(i))
 const bidForm=menu?'<form class="hostBid" onsubmit="event.preventDefault();bid(+this.player.value,this.amount.valueAsNumber)"><small>Ставка игрока · демо</small><div class="actions"><select aria-label="Кто делает ставку" name="player" onchange="this.form.amount.max=limits[+this.value]">'+menu+'</select><input aria-label="Сумма ставки" name="amount" type="number" step="1" required min="'+nextBid()+'" max="'+limits[bidder]+'" value="'+nextBid()+'"><button>Поставить</button></div></form>':'<small>Нет доступных ставок</small>'
 const toolbar = auction ? '<div class="evFoot">'+bidForm+btn('Закрыть торги','confirmEvent()','primary',paused)+'</div>' :
 '<div class="evFoot"><div><small>Получатель</small><b>'+(nominee<0?'Ожидаем выбор':esc(names[nominee]))+'</b></div>'+btn('Подтвердить передачу','confirmEvent()','primary',paused||nominee<0)+'</div>'
 const tag='<div class="evMeta"><span>История　/　'+nominal()+' очков</span>'+(auction&&paused?'':auction?'<span>До конца торгов　<b id="bidClock"></b></span>':'<span>Передаёт　<b>'+esc(names[giver])+'</b></span>')+'</div>'
 const leader=last?esc(names[last.i]):'Ставок пока нет'
 const crown='<div class="evHero"><small>Текущая ставка</small><strong>'+(last?last.amount:'—')+'</strong><span>'+leader+'</span></div>'
 const entries=bids.map((b,j)=>'<div class="evEntry"><small>'+String(j+1).padStart(2,'0')+'</small><span>'+esc(names[b.i])+'</span><b>'+b.amount+'</b></div>')
 const log='<div class="evLog"><h3>Ход торгов</h3>'+ (entries.join('')||'<small>Первая ставка от '+nominal()+'</small>')+'</div>'
 const ladder='<div class="evSteps">'+(entries.join('')||'<small>Ожидаем первую ставку</small>')+'</div>'
 let body
 if(auction){
  if(eventLayout===2)body='<div class="evTrend"><h3>Ход торгов</h3>'+ladder+'</div><div class="evSummary"><span>Лидирует　<b>'+leader+'</b></span><span>Минимальная ставка　<b>'+nextBid()+'</b></span></div>'
  else if(eventLayout===3)body='<div class="evSplit desk">'+log+'<aside class="evDesk"><small>Лидер торгов</small><h3>'+leader+'</h3><strong>'+(last?.amount??'—')+'</strong><small>Минимум　'+nextBid()+'</small></aside></div>'
  else body='<div class="evSplit">'+crown+log+'</div>'
 }else{
  const choices=names.map((name,i)=>{
   const selected=i===nominee, disabled=i===giver||paused
   return '<button class="evChoice '+(selected?'selected':'')+'" aria-pressed="'+selected+'" onclick="chooseNominee('+i+')" '+(disabled?'disabled':'')+'><span>'+esc(name)+'</span><small>'+(i===giver?'передаёт':selected?'✓ выбран':scores[i]+' очк.')+'</small></button>'
  }).join('')
  const selection='<div class="evChoices">'+choices+'</div>'
  const target=nominee<0?'Ожидаем выбор':esc(names[nominee])
  const route='<div class="evRoute"><div><small>От кого</small><b>'+esc(names[giver])+'</b></div><i>→</i><div><small>Кому</small><b>'+target+'</b></div></div>'
  if(eventLayout===2)body=route+selection
  else if(eventLayout===3)body='<div class="evSplit desk">'+selection+'<aside class="evDesk"><small>Получает вопрос</small><h3>'+target+'</h3><strong>'+nominal()+'</strong><small>очков за ответ</small></aside></div>'
  else body=selection
 }
 return '<div class="special ev'+eventLayout+'">'+tag+'<h2>'+title+'</h2><p>'+(auction?'Игроки сами выбирают сумму повышения.':'Игрок '+esc(names[giver])+' выбирает, кому передать вопрос.')+'</p>'+body+toolbar+'</div>'
}
