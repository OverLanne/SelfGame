// Two unused hard cards per theme in the demonstration pack.
const finalBank = {
 Музыка:[['Кто написал «Искусство фуги»?','Иоганн Себастьян Бах'],['Какой интервал делит октаву пополам?','Тритон']],
 История:[['Какой мир завершил Тридцатилетнюю войну?','Вестфальский'],['В каком городе состоялся конгресс 1814–1815 годов?','Вена']],
 Космос:[['Какой спутник обладает плотной азотной атмосферой?','Титан'],['На какой планете находится равнина Эллада?','Марс']],
 Спорт:[['Какой вид завершает мужское десятиборье?','Бег на 1500 метров'],['Какая дистанция завершает женское семиборье?','800 метров']],
 Кино:[['Кто снял «Семь самураев»?','Акира Куросава'],['Кто написал музыку к фильму «Психо» Хичкока?','Бернард Херрманн']],
 Природа:[['Как называется симбиоз гриба с корнями растения?','Микориза'],['Какие клетки костной ткани разрушают костный матрикс?','Остеокласты']],
 Города:[['На каких двух реках расположен Лион?','Рона и Сона'],['В каком городе находится Альгамбра?','Гранада']],
 Слово:[['Как называется утрата звука в начале слова?','Афереза'],['Как называется перестановка звуков в слове?','Метатеза']],
 Наука:[['В каких единицах измеряют каталитическую активность в СИ?','Катал'],['Какая частица переносит сильное взаимодействие между кварками?','Глюон']],
 Искусство:[['Кто написал «Менины»?','Диего Веласкес'],['Кто создал скульптуру «Граждане Кале»?','Огюст Роден']],
 Книги:[['Кто написал «Имя розы»?','Умберто Эко'],['Кто написал «Игру в бисер»?','Герман Гессе']],
 Техника:[['Как называется отклонение оси гироскопа под действием момента сил?','Прецессия'],['В честь кого названа единица индуктивности?','Джозеф Генри']]
}
const finalLayout = [1,2,3].includes(+params.get('final')) ? +params.get('final') : 2
let finalState
function startFinal(demo=false){
 if(demo)names.forEach((_,i)=>scores[i]=[800,1200,900,700,600,500,400,300][i])
 const turnOrder=names.map((_,i)=>i).sort((a,b)=>scores[a]-scores[b]||a-b)
 const pool=Object.keys(finalBank)
 if(!demo)for(let i=pool.length-1;i>0;i--){const j=Math.floor(Math.random()*(i+1));[pool[i],pool[j]]=[pool[j],pool[i]]}
 finalState={stage:'topics',topics:pool.slice(0,Math.min(pool.length,names.length+1,5)),removed:[],turnOrder,stakes:[],answers:[],results:[],visible:-1,openList:null,card:null,demo}
 phase='final'
 if(demo){
  eliminate(0,false)
  const step=params.get('step')
  if(['stakes','question','result'].includes(step)){
   while(finalState.stage==='topics')eliminate(0,false)
   const count=Math.min(3,names.length)
   names.slice(0,step==='stakes'?count:names.length).forEach((_,i)=>finalState.stakes[i]=Math.min(scores[i],i===2?450:i===0||i===1?300:150))
   if(step!=='stakes')finalState.stage='question'
   if(step==='question')names.slice(0,Math.min(2,names.length-1)).forEach((_,i)=>finalState.answers[i]=i%2?'Ясудзиро Одзу':finalState.card[1])
   if(step==='result'){
    names.forEach((_,i)=>finalState.answers[i]=i%2?'Ясудзиро Одзу':finalState.card[1])
    finalState.stage='review';finalState.visible=0
    if(names.length>1){finalJudge(true);showFinalAnswer()}
   }
  }
 }
 finalDraw()
}
function eliminate(pos,draw=true){
 const f=finalState
 if(f.stage!=='topics'||pos<0||pos>=f.topics.length)return
 const who=f.turnOrder[f.removed.length%names.length]
 f.removed.push({name:f.topics.splice(pos,1)[0],who})
 if(f.topics.length===1){
  f.stage='stakes'
  const cards=finalBank[f.topics[0]]
  f.card=cards[f.demo?0:Math.floor(Math.random()*cards.length)]
 }
 if(draw)finalDraw()
}
function finalSubmit(e){
 e.preventDefault()
 const form=e.target,f=finalState,i=Number(form.player.value)
 if(f.stage==='stakes'&&f.stakes[i]===undefined){
  const n=Number(form.entry.value)
  if(!Number.isInteger(n)||n<0||n>Math.max(0,scores[i]))return
  f.stakes[i]=n
  if(names.every((_,j)=>f.stakes[j]!==undefined))f.stage='question'
 }else if(f.stage==='question'&&f.answers[i]===undefined){
  f.answers[i]=form.entry.value.trim()||'Без ответа'
  if(names.every((_,j)=>f.answers[j]!==undefined))f.stage='review'
 }
 dialog.close();finalDraw()
}
function finalEntry(){
 const f=finalState,bet=f.stage==='stakes',pending=names.map((_,i)=>i).filter(i=>(bet?f.stakes:f.answers)[i]===undefined)
 if(!pending.length)return
 modal(bet?'Закрытая ставка · пульт игрока':'Ответ · пульт игрока','<form onsubmit="finalSubmit(event)"><label>Игрок<select name="player" onchange="finalLimit(this.form)">'+pending.map(i=>'<option value="'+i+'">'+esc(names[i])+'</option>').join('')+'</select></label><label>'+(bet?'Ставка':'Ответ')+'<input name="entry" '+(bet?'required type="number" min="0" step="1" value="0"':'maxlength="240"')+'></label><small id="finalHint"></small><div class="actions">'+btn('Отмена','dialog.close();return false')+'<button class="primary">Отправить</button></div></form>')
 finalLimit(dialog.querySelector('form'))
}
function finalLimit(form){
 if(finalState.stage!=='stakes')return
 const max=Math.max(0,scores[Number(form.player.value)])
 form.entry.max=max;el('finalHint').textContent='От 0 до '+max+' очков'
}
function showFinalAnswer(){
 const f=finalState
 if(f.stage!=='review'||f.visible>=f.results.length)return
 if(f.results.length===names.length)f.stage='done'
 else f.visible=f.results.length
 finalDraw()
}
function finalJudge(ok){
 const f=finalState,i=f.results.length
 if(f.stage!=='review'||i>=names.length||f.visible!==i)return
 const delta=ok?f.stakes[i]:-f.stakes[i]
 scores[i]+=delta;f.results.push(delta);record('Финал',names[i],signed(delta))
 finalDraw()
}
function toggleFinalList(){
 const f=finalState
 f.openList=f.openList===f.stage?null:f.stage
 finalDraw()
 el('toggleFinalList').focus({preventScroll:true})
}
function hostSubmissions(bet,progress){
 const f=finalState,open=f.openList===f.stage
 const label=(open?'Скрыть':'Открыть')+(bet?' список ставок':' список ответов')
 const icon='<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><path d="M9 6h11M9 12h11M9 18h11M4 6h.1M4 12h.1M4 18h.1"/></svg>'
 const button='<button id="toggleFinalList" class="listIcon" title="'+label+'" aria-label="'+label+'" aria-expanded="'+open+'" aria-controls="finalSubmissions" onclick="toggleFinalList()">'+icon+'</button>'
 const values=bet?f.stakes:f.answers
 const cards=open?names.map((name,i)=>{
  const sent=values[i]!==undefined
  const value=sent?(bet?values[i]+' очк.':esc(values[i])):(bet?'Ожидаем ставку':'Ожидаем ответ')
  return '<article class="submission '+(sent?'received':'')+'"><small>'+esc(name)+'</small><b>'+value+'</b></article>'
 }).join(''):''
 return '<section class="hostCollection"><div class="fAction"><h3>'+(bet?'Ставки приняты':'Ответы приняты')+'</h3><strong>'+progress+' / '+names.length+'</strong>'+button+btn('Открыть пульт игрока','finalEntry()','primary')+'</div><div id="finalSubmissions" '+(open?'':'hidden')+'><small>Только ведущему</small><div class="submissionGrid">'+cards+'</div></div></section>'
}
function finalDraw(){
 if(finalState.stage==='done'){showResults();return}
 const f=finalState,idx=f.visible,who=f.turnOrder[f.removed.length%names.length]
 const titles={topics:'Исключение тем',stakes:'Закрытые ставки',question:'Последний вопрос',review:'Проверка ответов',done:'Итоги игры'}
 const isTopics=f.stage==='topics', bet=f.stage==='stakes', asking=f.stage==='question',review=f.stage==='review'
 const badge=(n,i)=>'<span class="fTopic">'+btn(esc(n)+'　×','eliminate('+i+')')+'</span>'
 const trail=f.removed.map(x=>'<li><span>'+esc(names[x.who])+'</span><s>'+esc(x.name)+'</s></li>').join('')
 const moves='<section class="fTrail"><h3>Исключены</h3><ul>'+trail+'</ul></section>'
 const prompt=isTopics?'Исключает '+esc(names[who]):bet?'Тема финала':asking?'Сложный вопрос':review?(idx<0?'Ответы собраны':'Ответ '+(idx+1)+' из '+names.length+' · '+esc(names[idx])):'Итоговый счёт'
 const mainTitle=isTopics?'Какую тему убрать?':bet?f.topics[0]:asking?f.card[0]:review?(idx<0?'Можно начать разбор':esc(f.answers[idx])):esc(pack)
 const progress=bet?f.stakes.filter(n=>n!==undefined).length:f.answers.filter(n=>n!==undefined).length
 let action='',detail=''
 if(isTopics){detail='<div class="fOptions">'+f.topics.map(badge).join('')+'</div>';action=moves}
 if(bet||asking){
  detail='<p>'+(bet?'Каждый ставит от 0 до своего счёта.':'Ответы принимаются индивидуально.')+'</p>'
  action=hostSubmissions(bet,progress)
 }
 if(review){
  if(idx<0){
   detail='<p>Все игроки отправили ответы.</p>'
   action='<section class="fAction">'+btn('Показать первый ответ','showFinalAnswer()','primary')+'</section>'
  }else{
   detail='<p>Ответ из пака　<b>'+f.card[1]+'</b></p>'
   const settled=idx<f.results.length
   const controls=settled?btn(f.results.length===names.length?'Подвести итоги':'Показать следующий ответ','showFinalAnswer()','primary'):btn('✓ Верно　+'+f.stakes[idx],'finalJudge(true)','yes')+btn('× Неверно　−'+f.stakes[idx],'finalJudge(false)','no')
   action='<section class="fAction"><h3>'+esc(names[idx])+'</h3><strong>'+(settled?'Счёт　'+scores[idx]:'Ставка　'+f.stakes[idx])+'</strong>'+controls+'</section>'
  }
 }
 const roster=names.map((n,i)=>'<div class="fPerson '+((isTopics&&i===who||review&&i===idx)?'current':'')+'"><span>'+esc(n)+'</span><b>'+((bet||asking)&&((bet?f.stakes:f.answers)[i]!==undefined)?'✓　':'')+scores[i]+'</b></div>').join('')
 const sideList=names.map((name,i)=>{
  const active=isTopics&&i===who||review&&i===idx
  const scored=i<f.results.length
  let status=''
  if(isTopics)status=i===who?'Исключает тему':f.removed.some(x=>x.who===i)?'Ход сделан':''
  if(bet)status=f.stakes[i]===undefined?'Выбирает ставку':'Ставка принята'
  if(asking)status=f.answers[i]===undefined?'Обдумывает ответ':'Ответ принят'
  if(review)status=scored?'Учтено · '+signed(f.results[i]):i===idx?'Идёт разбор':'В очереди'
  const received=bet&&f.stakes[i]!==undefined||asking&&f.answers[i]!==undefined
  const avatar=received?'<span class="initial sentCheck" aria-hidden="true">✓</span>':'<span class="initial" aria-hidden="true">'+esc(Array.from(name)[0])+'</span>'
  return '<div class="sidePlayer '+(active?'on':'')+'">'+avatar+'<div><b>'+esc(name)+'</b>'+(status?'<small>'+status+'</small>':'')+'</div><strong>'+scores[i]+'</strong></div>'
 }).join('')
 const stages=['Темы','Ставки','Вопрос','Разбор'],active=['topics','stakes','question','review','done'].indexOf(f.stage)
 const steps='<nav class="fSteps">'+stages.map((label,i)=>'<span class="'+(i===active?'active':'')+'">'+(i<active?'✓　':'')+label+'</span>').join('')+'</nav>'
 el('app').innerHTML='<main class="wrap final f'+finalLayout+'"><div class="bar"><div><small>'+esc(pack)+'</small><h1>Финал</h1></div>'+steps+'</div><div class="fLayout"><aside class="panel"><h2>Игроки　<small>'+names.length+'</small></h2>'+(finalLayout===2?sideList:roster)+'</aside><section class="panel fWork"><div class="line"><h2>'+titles[f.stage]+'</h2><small>'+(isTopics?'Осталось тем · '+f.topics.length:esc(f.topics[0]))+'</small></div><div class="fContent"><div class="fHero"><small>'+prompt+'</small><h3>'+mainTitle+'</h3>'+detail+'</div>'+action+'</div></section></div></main>'
}
