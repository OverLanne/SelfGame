// Local replay of the host events, with individual states available for design review.
function playerStart(){
 const stages=['lobby','check','round','themes','build','waiting','choose']
 const durations=[1900,2300,2000,3000,1100,1800]
 const topics=['Музыка','История','Космос','Спорт']
 const others=['Анна','Илья','Маша','Лена','Олег','Даша','Марк']
 const alias='Павел',watch=params.get('role')==='watch',first=watch?'Анна':alias
 let phase,transition,locked=false
 function playerBar(){
  return '<div class="pBar"><div><b>'+alias+'</b><span>0 очков</span></div><span>Раунд 1 из 3</span></div>'
 }
 function roster(){
  return '<details class="list playersInGame" '+(matchMedia('(min-width:651px)').matches?'open':'')+'><summary>Игроки <span class="count">8</span></summary><div class="roster">'+[alias,...others].map(n=>'<div class="row '+(n===alias?'my':'')+'"><span class="avatar">'+n[0]+'</span><strong>'+n+'</strong><small>0</small></div>').join('')+'</div></details>'
 }
 function field(){
  const picking=phase==='choose'&&!watch
  const lines=topics.map((topic,i)=>'<div class="boardLine" style="--i:'+i+'"><strong>'+topic+'</strong>'+[100,200,300,400,500].map(value=>'<button type="button" data-index="'+i+'" data-price="'+value+'" aria-label="'+topic+', '+value+' очков" '+(picking?'':'disabled')+'>'+value+'</button>').join('')+'</div>').join('')
  const status=phase==='build'?'Открываем игровое поле':phase==='waiting'?'Ожидаем разрешения ведущего':watch?'Выбирает Анна':'Ваш ход'
  const instruction=phase==='build'?'4 темы · 20 вопросов':phase==='waiting'?'Первый выбор · '+first:watch?'Ожидайте выбора вопроса.':'Выберите тему и стоимость вопроса.'
  app.innerHTML='<div class="pGame">'+playerBar()+'<div class="pColumns">'+roster()+'<section class="panel field"><small class="kicker">'+status+'</small><h1>Игровое поле</h1><p>'+instruction+'</p><div class="boardRows '+(phase==='build'?'building':'')+'">'+lines+'</div></section></div></div>'
  app.querySelector('.boardRows').onclick=e=>{
   const b=e.target.closest('button')
   if(!b||b.disabled||locked||!picking)return
   locked=true
   app.querySelectorAll('.boardLine button').forEach(node=>node.disabled=true)
   b.classList.add('picked')
   app.querySelector('.field .kicker').textContent='Выбор принят'
   app.querySelector('.field p').textContent=topics[Number(b.dataset.index)]+' · '+b.dataset.price+' очков'
  }
 }
 function pauseScreen(){
  clearTimeout(transition)
  phase='pause'
  app.querySelectorAll('video,audio').forEach(media=>media.pause())
  const ghost='<div class="pausedBackdrop" aria-hidden="true" inert>'+Array.from({length:24},()=>'<i></i>').join('')+'</div>'
  app.innerHTML='<div class="pGame pausedGame">'+playerBar()+'<div class="pauseScene">'+ghost+'<section class="pauseCard" role="status"><div class="pauseGlyph" aria-hidden="true"><i></i><i></i></div><h1>Игра на паузе</h1><p>Ведущий приостановил игру.</p><small>Пульт откроется автоматически, когда игра продолжится.</small></section></div></div>'
 }
 function show(stage){
  phase=stage
  if(stage==='lobby'||stage==='check'){
   lobby({alias,code:'SG-P8K4'})
   if(stage==='check')app.querySelector('.statusText').textContent='Ведущий проверяет пак'
  }else if(stage==='round'||stage==='themes'){
   const listing=stage==='themes'
   app.innerHTML='<div class="pGame">'+playerBar()+'<section class="panel announcement"><div class="kicker">'+(listing?'Раунд 1 · Темы':'Вечер викторин')+'</div><h1>'+(listing?'Темы раунда':'Раунд 1')+'</h1>'+(listing?'<div class="topicCards">'+topics.map((t,i)=>'<b style="--i:'+i+'">'+t+'</b>').join('')+'</div>':'<p>4 темы　·　20 вопросов</p><div class="firstTurn">Первым выбирает <b>'+first+'</b></div>')+'</section></div>'
  }else field()
 }
 function play(i){
  show(stages[i])
  if(i<durations.length)transition=setTimeout(()=>play(i+1),durations[i])
 }
 if(params.get('start')==='pause')pauseScreen()
 else if(params.get('start')==='play')play(0)
 else show(stages.includes(params.get('start'))?params.get('start'):'lobby')
 window.addEventListener('pagehide',()=>clearTimeout(transition),{once:true})
}
