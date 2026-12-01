// A single sample room is used in all six layout previews.
function playerEvent(){
 const layout=[1,2,3].includes(+params.get('variant'))?+params.get('variant'):(params.get('special')==='cat'?2:1)
 const auction=params.get('special')==='auction',watch=params.get('role')==='watch'
 const me='Павел',giver=watch?'Анна':me,eligible=['Анна','Илья','Маша','Лена'].filter(n=>n!==giver)
 const title=auction?'Аукцион':'Кот в мешке',price=300,limit=auction&&watch?450:800
 const bids=[{name:'Анна',amount:300},{name:'Маша',amount:400},{name:'Илья',amount:500}]
 let nominee=eligible.includes('Илья')?'Илья':eligible[0],sent=watch,confirmed=false,closed=false
 const deadline=performance.now()+10000
 const scores={Анна:600,Илья:950,Маша:400,Лена:200}
 const latest=()=>bids[bids.length-1]
 function label(name){return name===me?'Вы':name}
 function button(text,attr,disabled=false){return '<button type="button" '+attr+(disabled?' disabled':'')+'>'+text+'</button>'}
 function candidate(name){
  const sel=nominee===name
  const contents=layout===2?'<small>'+name+'</small><strong>'+scores[name]+' очков'+(sel?' <span class="choiceMark">✓</span>':'')+'</strong>':'<span class="token">'+name[0]+'</span><b>'+name+'</b><span class="choiceMark">'+(sel?'✓':'')+'</span>'
  return button(contents,'class="candidate" data-name="'+name+'" aria-pressed="'+sel+'"',sent)
 }
 function cat(){
  const route='<div class="exchange"><div><small>От кого</small><b>'+label(giver)+'</b></div><i>→</i><div><small>Кому</small><b>'+label(nominee)+'</b></div></div>'
  if(watch)return '<h2>'+(confirmed?'Передача подтверждена':'Выбор получателя')+'</h2>'+route+'<div class="eventAction"><small role="status">'+(confirmed?'Илья отвечает на вопрос.':'Ожидаем подтверждения ведущего.')+'</small></div>'
  const choices='<div class="candidates">'+eligible.map(candidate).join('')+'</div>'
  const heading=sent?(confirmed?'Передача подтверждена':'Выбор отправлен'):'Кому передать вопрос?'
  const status=confirmed?'На вопрос отвечает '+nominee+'.':sent?'Ожидаем подтверждения ведущего.':'Отвечать будет выбранный игрок.'
  const target='<div class="target"><span class="bigToken">'+nominee[0]+'</span><div><small>Получатель вопроса</small><strong>'+nominee+'</strong></div></div>'
  const content=layout===1?choices:layout===2?route+choices:target+'<label class="pickLabel">Игрок<select id="nominee" '+(sent?'disabled':'')+'>'+eligible.map(n=>'<option '+(n===nominee?'selected':'')+'>'+n+'</option>').join('')+'</select></label>'
  return '<h2>'+heading+'</h2>'+content+'<div class="eventAction"><small role="status">'+status+'</small>'+(!sent?button('Передать вопрос','class="primary" id="sendChoice"'):'')+'</div>'
 }
 function sale(){
  const {name,amount}=latest(),next=amount+1
  const clock='<div class="saleTime"><span>До конца торгов</span><b id="saleClock"></b><div><i></i></div></div>'
  const leader='<div class="saleLeader"><small>Текущая ставка</small><strong>'+amount+'</strong><span>'+label(name)+'</span></div>'
  const log='<div class="bidLog"><small>Ход торгов</small><ol>'+bids.map(b=>'<li><span>'+label(b.name)+'</span><b>'+b.amount+'</b></li>').join('')+'</ol></div>'
  const ring='<div class="bidRing"><div><b>'+amount+'</b><small>'+label(name)+'</small></div></div>'
  const body=layout===1?leader+clock:layout===2?log+'<div class="leadStrip">Лидирует <b>'+label(name)+' · '+amount+'</b></div>'+clock:'<div class="saleDial">'+ring+'<div><small>Лидер торгов</small><h2>'+label(name)+'</h2><span>Номинал · 300 очков</span></div></div>'+clock
  const status=closed?(name===me?'Вы выиграли торги.':'Торги выиграл игрок '+name+'.'):name===me?'Ваша ставка принята.':next>limit?'Ваш предел · '+limit+' очков. Для повышения нужно минимум '+next+'.':'Ваш предел · '+limit+' очков'
  if(closed||name===me||next>limit)return body+'<div class="eventAction"><small role="status">'+status+'</small>'+button(closed?'Торги завершены':name===me?'Вы лидируете':'Предел достигнут','class="primary"',true)+'</div>'
  return body+'<form class="customBid"><label for="bidAmount">Ваша ставка</label><small id="bidLimits">От '+next+' до '+limit+' очков</small><input id="bidAmount" type="number" inputmode="numeric" min="'+next+'" max="'+limit+'" step="1" value="'+next+'" required aria-describedby="bidLimits"><button class="primary" id="raise">Поставить</button></form>'

 }
 function draw(){
  app.innerHTML='<div class="eventPlayer design'+layout+' '+(auction?'sale':'cat')+'"><div class="pBar"><div><b>'+me+'</b><span>'+limit+' очков</span></div><span>Раунд 1 из 3</span></div><section class="panel eventSurface"><div class="eventHead"><small>История　/　'+price+' очков</small><h1>'+title+'</h1></div><div class="eventBody">'+(auction?sale():cat())+'</div></section></div>'
  app.querySelectorAll('[data-name]').forEach(b=>b.onclick=()=>{if(!sent){nominee=b.dataset.name;draw()}})
  const select=app.querySelector('#nominee')
  if(select)select.onchange=()=>{nominee=select.value;draw()}
  const send=app.querySelector('#sendChoice')
  if(send)send.onclick=()=>{sent=true;draw();setTimeout(()=>{confirmed=true;draw()},3200)}
  const form=app.querySelector('.customBid')
  if(form)form.onsubmit=e=>{
   e.preventDefault()
   const amount=form.querySelector('input').valueAsNumber
   if(performance.now()>=deadline||closed||latest().name===me||!Number.isSafeInteger(amount)||amount<=latest().amount||amount>limit)return
   bids.push({name:me,amount});draw()
   if(!bids.some(b=>b.name===me&&b.amount<amount))setTimeout(()=>{
    if(performance.now()<deadline&&latest().name===me&&amount+1<=900){bids.push({name:'Илья',amount:Math.min(amount+50,900)});draw()}
   },2300)
  }
  if(auction)paintClock()
 }
 function paintClock(){
  const left=Math.max(0,deadline-performance.now())
  app.querySelector('.eventPlayer').style.setProperty('--left',left/100+'%')
  app.querySelector('#saleClock').textContent='0:'+String(Math.ceil(left/1000)).padStart(2,'0')
  if(!left&&!closed){closed=true;draw()}
 }
 draw()
 if(auction){const interval=setInterval(()=>{paintClock();if(closed)clearInterval(interval)},120)}
 else if(watch)setTimeout(()=>{confirmed=true;draw()},3200)
 if(auction&&watch)setTimeout(()=>{
  if(!closed&&performance.now()<deadline){bids.push({name:'Анна',amount:735});draw()}
 },3000)
}
