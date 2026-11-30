const resultsStyle = [1,2,3].includes(+params.get('results')) ? +params.get('results') : 4
const winnerCrown = '<svg class="winnerCrown" aria-label="Первое место" role="img" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"><path d="m2 7 5.5 4L12 4l4.5 7L22 7l-2 11H4Z"/><path d="M5 21h14"/></svg>'
function standings(){
 const rows=names.map((name,i)=>({name,score:scores[i],change:finalState.results[i]})).sort((a,b)=>b.score-a.score)
 let place=1
 rows.forEach((row,i)=>{if(i && row.score!==rows[i-1].score)place=i+1;row.place=place})
 return rows
}
function resultPlace(row){
 return '<span class="rank">'+row.place+'</span>'
}
function changeMeter(value,limit){
 const tone=value>0?'gain':value<0?'loss':'even'
 return '<div class="scoreChange '+tone+'"><b>'+signed(value)+'</b><span aria-hidden="true"><i style="width:'+Math.abs(value)/limit*100+'%"></i></span></div>'
}
function resultTable(rows,chart,limit){
 if(!rows.length)return ''
 return '<table class="scoreTable"><thead><tr><th>Место</th><th>Игрок</th>'+(chart?'<th>Финал</th>':'')+'<th>Очки</th></tr></thead><tbody>'+rows.map(row=>{
  const change=chart?'<td>'+changeMeter(row.change,limit)+'</td>':''
  return '<tr data-place="'+row.place+'"><td>'+resultPlace(row)+'</td><td>'+esc(row.name)+(row.place===1?winnerCrown:'')+'</td>'+change+'<td>'+row.score+'</td></tr>'
 }).join('')+'</tbody></table>'
}
function showResults(){
 const rows=standings()
 const limit=Math.max(1,...rows.map(row=>Math.abs(row.change)))
 const podium=rows.filter(row=>row.place<=3).sort((a,b)=>[2,1,3].indexOf(a.place)-[2,1,3].indexOf(b.place))
 const stage='<div class="awardStage">'+podium.map(row=>'<article data-place="'+row.place+'"><small>'+row.place+' место</small><strong>'+esc(row.name)+'</strong><b>'+row.score+' очк.</b>'+(resultsStyle===4?changeMeter(row.change,limit):'')+(row.place===1?winnerCrown:'')+'</article>').join('')+'</div>'
 const content=(resultsStyle===2||resultsStyle===4)?stage+resultTable(rows.filter(row=>row.place>3),resultsStyle===4,limit):resultTable(rows,resultsStyle===3,limit)
 el('app').innerHTML='<section class="results style'+resultsStyle+'"><header><div><small>'+esc(pack)+'</small><h1>Итоги игры</h1></div><button onclick="back()">В лобби</button></header><div class="resultSheet">'+content+'</div></section>'
 const places=[...new Set(rows.map(row=>row.place))].reverse()
 const sheet=document.querySelector('.resultSheet')
 places.forEach((place,i)=>setTimeout(()=>{
  sheet.querySelectorAll('[data-place="'+place+'"]').forEach(row=>row.classList.add('announced'))
 },reduced?0:100+i*650))
}
function resultDemo(){
 startFinal(true)
 const f=finalState
 while(f.stage==='topics')eliminate(0,false)
 names.forEach((_,i)=>{f.stakes[i]=Math.min(scores[i],[300,500,400,200,250,150,100,50][i]);f.answers[i]=i%3===1?'Без ответа':f.card[1]})
 f.stage='review';f.visible=-1
 names.forEach((_,i)=>{showFinalAnswer();finalJudge(i%3!==1)})
}
