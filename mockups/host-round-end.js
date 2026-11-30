let roundStartScores=scores.slice()
function roundEnd(){
 phase='roundEnd';paused=false
 cover(esc(pack),'Раунд '+(round+1)+' завершён','<p>'+themes[round].length+' темы　·　Закрыто ячеек: '+seen.size+' из 20</p><div class="chips">'+themes[round].map(t=>'<span>'+esc(t)+'</span>').join('')+'</div>',btn('Показать итоги раунда →','roundSummary()','primary'))
}
function roundSummary(){
 phase='roundSummary'
 const rows=names.map((name,i)=>({name,total:scores[i],delta:scores[i]-roundStartScores[i]})).sort((a,b)=>b.total-a.total)
 const limit=Math.max(1,...rows.map(row=>Math.abs(row.delta)))
 let place=1
 const body=rows.map((r,i)=>{
  if(i && r.total!==rows[i-1].total)place=i+1
  return '<tr><td><span class="rank">'+place+'</span></td><td>'+esc(r.name)+'</td><td>'+changeMeter(r.delta,limit)+'</td><td>'+r.total+'</td></tr>'
 }).join('')
 el('app').innerHTML='<section class="results midRound"><header><div><small>'+esc(pack)+' · Раунд '+(round+1)+' из 3</small><h1>Итоги раунда</h1></div></header><div class="resultSheet"><table class="scoreTable"><thead><tr><th>Место</th><th>Игрок</th><th>За раунд</th><th>Общий счёт</th></tr></thead><tbody>'+body+'</tbody></table><div class="summaryFooter">'+btn(round<2?'Начать раунд '+(round+2)+' →':'Перейти к финалу →',round<2?'nextRound()':'startFinal()','primary')+'</div></div></section>'
}
function roundEndDemo(summary){
 round=1
 roundStartScores=names.map((_,i)=>[800,900,600,400,500,350,200,100][i])
 names.forEach((_,i)=>scores[i]=roundStartScores[i]+[400,-200,700,200,-100,150,0,100][i])
 seen=new Set(Array.from({length:20},(_,i)=>i))
 roundEnd()
 if(summary)roundSummary()
}
function mediaFailure(player){
 if(player!==el('mediaPlayer')||!['media','review'].includes(phase))return
 const label=mediaKind()==='video'?'Видео':'Аудио'
 const review=phase==='review'
 modal('Ошибка воспроизведения','<p class="confirmCopy">'+(review?'Запись ответа не удалось воспроизвести.':'Запись вопроса не удалось воспроизвести. Можно повторить запуск или зачитать вопрос и открыть приём сигналов.')+'</p><div class="actionSubject"><b>'+label+' · '+(review?'ответ':'вопрос')+'</b><small>'+esc(questionContext())+'</small></div><div class="actions">'+btn(review?'К полю':'Пропустить вопрос',review?'dialog.close();closeCell()':'skipBox()')+(review?'':btn('Открыть приём сигналов','manualSignals()','',paused))+btn('Повторить','retryPlayback()','primary',paused)+'</div>')
 dialog.setAttribute('aria-label','Ошибка воспроизведения')
}
function manualSignals(){
 if(phase!=='media'||paused)return
 dialog.close();phase='buzzing';setClock(buzz);render()
}
function retryPlayback(){
 dialog.close()
 const player=el('mediaPlayer')
 if(!player||paused)return
 player.load()
 player.play().catch(error=>{if(!['AbortError','NotAllowedError'].includes(error.name))mediaFailure(player)})
}
