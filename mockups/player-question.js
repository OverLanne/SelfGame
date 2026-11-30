// Mock events share one clock. Media is presented by the host; the remote displays its status.
function playerQuestion(){
 const layout=[1,2,3].includes(+params.get('question'))?+params.get('question'):2
 const cards={
  text:['История','В каком году основан Санкт-Петербург?'],
  photo:['Природа','Как называется растение на фотографии?'],
  video:['Природа','Какого цвета бутон в начале записи?'],
  audio:['Музыка','Какое трезвучие звучит в начале мелодии?']
 }
 const kind=Object.hasOwn(cards,params.get('kind'))?params.get('kind'):'text'
 const [topic,prompt]=cards[kind],media=kind==='audio'||kind==='video'
 const watching=params.get('role')==='watch'
 const speaker=watching?'Илья':'Павел'
 const states={
  read:[media?'Воспроизведение':'Чтение вопроса',media?(kind==='audio'?'Слушайте запись ведущего':'Смотрите видео на общем экране'):'Ведущий читает вопрос',media?(kind==='video'?2.5:1.5):8],
  open:['Приём сигналов','Можно отвечать',10],
  speak:[watching?'Время на ответ':'Устный ответ',watching?'Отвечает '+speaker:'Вы отвечаете · скажите ответ вслух',10],
  judge:['Ожидание решения',watching?'Ведущий оценивает ответ Ильи':'Ведущий оценивает ваш ответ',0],
  closed:['Приём завершён','Ожидаем ведущего',0]
 }
 let phase=Object.hasOwn(states,params.get('state'))?params.get('state'):(watching?'speak':'read'),until
 const seconds=n=>'0:'+String(Math.ceil(n)).padStart(2,'0')
 const wave='<div class="pqWave" aria-hidden="true">'+Array.from({length:55},(_,i)=>'<i style="height:'+(20+65*Math.abs(Math.sin(i*.65)*Math.cos(i*.19)))+'%"></i>').join('')+'</div>'
 function attachment(){
  if(kind==='text')return ''
  if(kind==='photo')return '<figure class="pqPhoto"><img src="answer-flower.jpg" alt="Золотистые цветы среди тонких зелёных листьев"></figure>'
  const visual=kind==='audio'?wave:'<img class="pqPoster" src="flower-poster.jpg" alt="Кадр из видео с цветком">'
  return '<figure class="pqMedia">'+visual+'<figcaption><b>'+(kind==='audio'?'Аудиофрагмент':'Видеофрагмент')+'</b><span>У ведущего</span></figcaption></figure>'
 }
 function enter(next){phase=next;draw()}
 function draw(){
  const [label,status,duration]=states[phase]
  until=performance.now()+duration*1000
  const icon=phase==='open'?'signal':phase==='speak'?(watching?'wait':'mic'):phase==='judge'||phase==='closed'?'wait':'lock'
  const paths={signal:'<path d="m13 2-8 12h6l-1 8 9-13h-6z"/>',lock:'<rect x="5" y="10" width="14" height="11" rx="3"/><path d="M8 10V7a4 4 0 0 1 8 0v3"/>',wait:'<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>',mic:'<rect x="9" y="2" width="6" height="13" rx="3"/><path d="M5 10a7 7 0 0 0 14 0M12 17v4m-4 0h8"/>'}
  const clock=duration?'<div class="pqClock"><span>'+label+'</span><b class="digits"></b><div class="pqTrack"><i></i></div></div>':'<div class="pqClock"><span>'+label+'</span></div>'
  const button='<div class="pqOrbit"><button type="button" class="buzz" '+(phase==='open'?'':'disabled')+'><svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">'+paths[icon]+'</svg><span>'+({speak:watching?'Ожидаем':'Ваш ответ',judge:'Ожидаем',closed:'Закрыто'}[phase]||'Ответить')+'</span></button></div>'
  const copy='<div class="pqText"><small>'+topic+'　/　300 очков</small><h1>'+prompt+'</h1>'+attachment()+'</div>'
  const hint='<div class="pqHint" role="status">'+status+'</div>'
  const consolePanel=layout===2?button+'<div class="pqSummary">'+clock+hint+'</div>':layout===3?'<div class="pqSummary">'+clock+hint+'</div>'+button:button+hint
  const self='<div class="pBar"><div><b>Павел</b><span>0 очков</span></div><span>Раунд 1 из 3</span></div>'
  app.innerHTML='<div class="pGame remote qv'+layout+' '+phase+'">'+self+'<details class="list pqPlayers" '+(matchMedia('(min-width:651px)').matches?'open':'')+'><summary>Игроки <span class="count">4</span></summary><div class="roster">'+['Павел','Анна','Илья','Маша'].map(n=>'<div class="row '+(watching&&phase==='speak'&&n===speaker?'answeringPlayer':'')+'"><b>'+n+'</b>'+(watching&&phase==='speak'&&n===speaker?'<span class="talkLabel">отвечает</span>':'')+'<small>0</small></div>').join('')+'</div></details><section class="pqCard">'+(layout===1?clock:'')+copy+'</section><div class="pqControl">'+consolePanel+'</div></div>'
  const buzz=app.querySelector('.buzz')
  buzz.onclick=()=>{if(phase==='open'&&performance.now()<until)enter('speak')}
  paint()
 }
 function paint(){
  const duration=states[phase][2]
  if(!duration)return
  const left=Math.max(0,(until-performance.now())/1000)
  app.querySelector('.remote').style.setProperty('--pct',left/duration*100+'%')
  app.querySelector('.digits').textContent=seconds(left)
  if(!left)enter(phase==='read'?'open':phase==='speak'?'judge':'closed')
 }
 draw()
 const timer=setInterval(paint,100)
 window.addEventListener('pagehide',()=>clearInterval(timer),{once:true})
}
