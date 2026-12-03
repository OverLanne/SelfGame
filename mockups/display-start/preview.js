const query = new URLSearchParams(location.search)
const scene = query.get('scene')
const selected = query.get('variant')
const variant = ['a', 'b', 'c'].includes(selected) ? selected : 'a'
const preview = document.querySelector('#preview')
const players = ['Анна', 'Илья', 'Маша', 'Павел', 'Лена', 'Олег', 'Даша', 'Марк']
const topics = ['Музыка', 'История', 'Космос', 'Спорт']
const prices = [100, 200, 300, 400, 500]
const capacity = 10
const factData = [
  { label: 'Раунды', total: 3, description: '20 вопросов в каждом', symbol: 'rounds' },
  { label: 'Кот в мешке', total: 4, description: 'Вопрос передают другому игроку', symbol: 'cat' },
  { label: 'Аукционы', total: 3, description: 'Отвечает игрок с наибольшей ставкой', symbol: 'auction' },
]

const iconPaths = {
  clock: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zm0 4v5l3 2',
  board: 'M4 5h16v14H4zm0 7h16M10 5v14m5-14v14',
  rounds: 'M5 7h14M5 12h14M5 17h14M7 5v4m5 1v4m5 1v4',
  cat: 'M4 12V5l5 3h6l5-3v7c0 4-3.5 6-8 6s-8-2-8-6Zm5 0h.1m5.9 0h.1M11 15h2',
  auction: 'm10 4 5 5-4 4-5-5Zm3 7 6 6m-15 3h10',
  players: 'M14 20v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2m20 0v-2a4 4 0 0 0-4-4M8 4a3 3 0 1 1 0 6 3 3 0 0 1 0-6Zm8 0a3 3 0 0 1 0 6',
  check: 'm5 12 4 4L19 6',
}

function icon(name) {
  return `<svg class="ui-icon" viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="${iconPaths[name]}"/></svg>`
}

function lobbyFacts() {
  return `<dl class="facts">${factData.map(({ label, total, description, symbol }) => `
    <div class="fact fact-${symbol}">
      <dt><span class="fact-icon">${icon(symbol)}</span><span>${label}</span></dt>
      <dd class="fact-total">${total}</dd>
      <dd class="fact-detail">${description}</dd>
    </div>`).join('')}</dl>`
}

function lobbyRoster(empty) {
  const content = empty ? `
    <div class="empty-roster">
      <span class="empty-icon">${icon('players')}</span>
      <strong>Пока нет игроков</strong>
      <small>Здесь появятся участники, когда войдут в лобби</small>
    </div>` : `
    <ul class="players lobby-players">
      ${players.map(name => `<li><span class="player-avatar" aria-hidden="true">${name[0]}</span><span class="seat-info"><strong>${name}</strong><small>В лобби</small></span></li>`).join('')}
      ${Array.from({ length: capacity - players.length }, (_, index) => `<li class="empty">Место ${players.length + index + 1}</li>`).join('')}
    </ul>`
  return `<section class="host-lobby-roster">
    <h2>Игроки <small>${empty ? 0 : players.length} / ${capacity}</small></h2>
    ${content}
  </section>`
}

function showLobby() {
  preview.className = 'waiting-surface lobby-preview'
  preview.innerHTML = `
    <div class="ambient-shapes" aria-hidden="true"></div>
    <section class="lobby-shell">
      <div class="panel lobby-panel">
        <div class="panel-head"><h1>Вечер викторин</h1></div>
        <div class="columns lobby-columns">
          <section class="waiting-card waiting-${variant}" aria-label="Ожидание и параметры игры">
            <div class="waiting-banner">
              <span class="waiting-mark">${icon('clock')}</span>
              <div><h2>Ожидаем старта игры</h2><p>Ведущий · Алексей</p></div>
            </div>
            ${lobbyFacts()}
          </section>
          ${lobbyRoster(query.get('players') === '0')}
        </div>
      </div>
    </section>`
}

function showAnnouncement(themes) {
  preview.className = 'playing-surface round-scene-surface announcement-preview'
  preview.innerHTML = `
    <div class="ambient-shapes" aria-hidden="true"></div>
    <div class="round-wrap">
      <div class="announcement-scenes">
        <section class="panel announcement round-opening">
          <div class="announcement-shapes" aria-hidden="true"><i></i><i></i><i></i></div>
          <small>${themes ? 'Раунд 1 · Темы' : 'Вечер викторин'}</small>
          <h1>${themes ? 'Темы раунда' : 'Раунд 1'}</h1>
          ${themes
            ? `<div class="topicCards">${topics.map((topic, index) => `<b style="--i: ${index}">${topic}</b>`).join('')}</div>`
            : '<p class="firstTurn">Первым выбирает <b>Анна</b></p>'}
        </section>
      </div>
    </div>`

  if (scene === 'complete' || scene === 'next') {
    preview.querySelector('h1').textContent = scene === 'complete' ? 'Раунд 1 завершён' : 'Раунд 2'
    preview.querySelector('.firstTurn').textContent = scene === 'complete' ? 'Сыграно 20 из 20 вопросов' : 'Первым выбирает Марк'
  }
  if (query.get('frame') !== 'still') {
    const replay = document.querySelector('#replay')
    replay.textContent = themes ? 'Повторить показ тем' : 'Повторить анонс'
    replay.hidden = false
    replay.addEventListener('click', () => {
      preview.getAnimations({ subtree: true })
        .filter(animation => animation.animationName === 'introFade')
        .forEach(animation => { animation.currentTime = 0; animation.play() })
    })
  }
  if (query.get('frame') === 'still') return
  const next = document.querySelector('#announcement-next')
  next.href = 'preview.html?v=5&scene=' + (themes ? 'intro' : 'themes')
  next.textContent = themes ? 'К анонсу раунда' : 'К темам раунда →'
  next.hidden = scene === 'complete' || scene === 'next'
  document.querySelector('.preview-controls').hidden = false
}

const waveStart = topics.length + 1
const stepCounts = { a: waveStart + topics.length + prices.length - 2, b: prices.length, c: 1 }
const progressLabel = {
  a: step => step < waveStart ? `Темы · ${step} / ${topics.length}` : 'Открываем вопросы',
  b: (step, total) => `Номиналы · ${step} / ${total}`,
}
let nextStep

const phaseNames = {
  read: 'Чтение вопроса', buzz: 'Сигналы приняты', speak: 'Устный ответ',
  reveal: 'Ответ открыт', pause: 'Пауза', bids: 'Торги открыты',
  summary: 'Промежуточные итоги', results: 'Итоги игры',
  'final-themes': 'Исключение тем', 'final-bets': 'Закрытые ставки',
  'final-question': 'Приём ответов', 'final-review': 'Перед раскрытием',
  'final-reveal': 'Разбор ответа',
  waiting: 'Ожидаем разрешения ведущего',
  choose: 'Выбирает Анна',
  prepare: 'Подготовка к чтению',
  signals: 'Приём сигналов открыт',
  review: 'Разбор вопроса',
  cat: 'Выбор получателя',
  auction: 'Торги открыты',
}

function phaseContent(phase) {
  const question = '<h3>В каком году основан Санкт-Петербург?</h3>'
  const tag = '<span class="q-tag">История <i></i> 300 очков</span>'
  const timer = (label, time, percent) => `<div class="phase-timer"><div>${label}<b>${time}</b></div><div class="timer-track"><i style="width:${percent}%"></i></div></div>`
  const head = (title, meta = '') => `<div class="game-panel-head"><h2>${title}</h2>${meta}</div>`
  const stage = content => `<div class="phase-stage">${content}</div>`
  const foot = (label, value) => `<div class="phase-foot"><strong>${label}</strong><span>${value}</span></div>`
  const finalTopic = '<span class="q-tag">Космос</span>'
  const finalQuestion = '<h3>Какой спутник Сатурна имеет плотную атмосферу?</h3>'
  switch (phase) {
    case 'read':
      return head('Вопрос', tag) + timer('Время на чтение', '0:07', 70) + stage(question)
    case 'buzz':
      return head('Вопрос', tag) + stage(question) + foot('Первой нажала', 'Анна')
    case 'speak':
      return head('Вопрос', tag) + timer('Время на ответ', '0:08', 80) +
        '<div class="speaker-card"><small>Отвечает</small><strong>Анна</strong></div>' + stage(question)
    case 'reveal':
      return head('Разбор вопроса', tag) + stage('<small>Правильный ответ</small><h3>1703 год</h3>') +
        foot('Вопрос', 'В каком году основан Санкт-Петербург?')
    case 'pause':
      return head('Игровое поле') + '<div class="pause-preview">' + stage('<span class="pause-symbol" aria-hidden="true">Ⅱ</span><h3>Игра на паузе</h3><p>Ожидаем продолжения игры</p>') + '</div>'
    case 'bids':
      return head('Аукцион', tag) + timer('До конца торгов', '0:04', 40) +
        stage('<small>Текущая ставка · Маша</small><h3>500 очков</h3>') +
        foot('Ход торгов', 'Илья · 300　→　Анна · 400　→　Маша · 500')
    case 'final-themes':
      return head('Исключение тем', '<small>Осталось тем · 3</small>') +
        stage('<small>Исключает Анна</small><h3>Выбор темы</h3><div class="final-options"><b>История</b><b>Космос</b><b>Музыка</b></div>') +
        foot('Исключена тема', 'Илья · Спорт')
    case 'final-bets':
      return head('Закрытые ставки') + stage('<small>Тема финала</small><h3>Космос</h3>') + foot('Ставки приняты', '5 из 8')
    case 'final-question':
      return head('Последний вопрос', finalTopic) + stage(finalQuestion) + foot('Ответы приняты', '3 из 8')
    case 'final-review':
      return head('Проверка ответов', finalTopic) + stage(finalQuestion) + foot('Ответы закрыты', 'Ведущий откроет первый ответ')
    case 'final-reveal':
      return head('Проверка ответов', finalTopic) + stage('<small>Ответ 1 из 8 · Анна</small><h3>Титан</h3><p>Ответ из пака · Титан</p>') +
        foot('Ставка Анны · 400 очков', 'Ожидаем оценки ведущего')
    case 'summary':
    case 'results':
      return standings(phase === 'results')
    case 'prepare':
      return `<div class="game-panel-head"><h2>Вопрос</h2>${tag}</div>
        <div class="phase-stage"><span class="stage-icon">${icon('clock')}</span><h3>Приготовьтесь к вопросу</h3><div class="prepare-track"><i></i></div></div>`
    case 'signals':
      return `<div class="game-panel-head"><h2>Вопрос</h2>${tag}</div>
        ${timer('До конца приёма сигналов','0:09',90)}<div class="phase-stage">${question}</div>`
    case 'review':
      return `<div class="game-panel-head"><h2>Вопрос</h2>${tag}</div>
        <div class="phase-stage">${question}</div>
        <div class="phase-foot"><strong>Ответ скрыт</strong><span>Ожидаем решения ведущего</span></div>`
    case 'cat':
      return `<div class="game-panel-head"><h2>Особое событие</h2>${tag}</div>
        <div class="phase-stage"><span class="stage-icon">${icon('cat')}</span><h3>Кот в мешке</h3>
        <p>Анна выбирает, кому передать вопрос.</p></div>
        <div class="handoff"><div><small>Передаёт</small><strong>Анна</strong></div>
        <span aria-hidden="true">→</span><div><small>Получатель</small><strong>Ожидаем выбор</strong></div></div>`
    case 'auction':
      return `<div class="game-panel-head"><h2>Особое событие</h2>${tag}</div>
        ${timer('До конца торгов','0:10',100)}
        <div class="phase-stage"><span class="stage-icon">${icon('auction')}</span><h3>Аукцион</h3>
        <div class="bid-value"><small>Начальная ставка</small><strong>300 <small>очков</small></strong></div></div>
        <div class="phase-foot"><strong>Ход торгов</strong><span>Ожидаем первую ставку</span></div>`
  }
}

function eventOption(phase, layout) {
  const cat = phase === 'cat'
  const trading = phase === 'bids'
  const title = cat ? 'Кот в мешке' : 'Аукцион'
  const heading = `<div class="event-heading"><span class="stage-icon">${icon(cat ? 'cat' : 'auction')}</span><div><small>Особое событие</small><h2>${title}</h2></div><span class="q-tag">История · 300 очков</span></div>`
  const person = (label, name, pending = false) => `<div class="person-box ${pending ? 'pending' : ''}"><small>${label}</small><b>${name}</b></div>`
  const transfer = person('Передаёт', 'Анна') + '<span class="route-arrow">→</span>' + person('Получатель', 'Ожидаем выбор', true)
  if (cat) {
    if (layout === 'a') return heading + `<div class="route-pair">${transfer}</div><p class="event-note">Анна выбирает, кому передать вопрос.</p>`
    if (layout === 'b') return heading + `<div class="cat-split"><div class="event-hero"><small>Вопрос передаёт</small><h3>Анна</h3></div><section class="recipient-list"><h3>Возможные получатели</h3><div>${players.slice(1).map(name => `<span>${name}</span>`).join('')}</div></section></div>`
    const step = query.get('step')
    const answering = step === 'answer'
    const assigned = answering || step === 'assigned'
    const title = answering ? 'В каком году основан Санкт-Петербург?' : assigned ? 'Вопрос передан' : 'Кому достанется вопрос?'
    const recipient = assigned ? 'Маша' : 'Ещё не выбран'
    const route = `<div class="cat-route">${person('От кого', 'Анна')}<span class="route-arrow" aria-hidden="true">→</span>${person('Кому', recipient, !assigned)}</div>`
    const answerClock = answering ? '<div class="event-clock cat-answer-clock"><span>Время на ответ · Маша</span><b data-seconds></b><progress max="10" value="10" aria-label="Оставшееся время ответа"></progress></div>' : ''
    return heading + `<div class="event-ticket"><div class="ticket-stub"><strong>300</strong><small>очков</small></div><div><small>История</small><h3>${title}</h3></div></div>` + route + answerClock
  }

  const bids = trading ? [['Илья',300],['Анна',400],['Маша',500]] : []
  const seconds = trading ? '0:04' : '0:10'
  const amount = trading ? '500' : '300'
  const label = trading ? 'Текущая ставка' : 'Начальная ставка'
  const leader = trading ? 'Лидирует Маша' : 'Ожидаем первую ставку'
  const clock = `<div class="event-clock"><span>До конца торгов</span><b>${seconds}</b><div class="timer-track"><i style="width:${trading ? 40 : 100}%"></i></div></div>`
  const price = `<div class="event-hero"><small>${label}</small><h3>${amount} <small>очков</small></h3><p>${leader}</p></div>`
  const ledger = bids.length ? `<ol class="event-ledger">${bids.map(([name,value])=>`<li><span>${name}</span><b>${value}</b></li>`).join('')}</ol>` : '<div class="ledger-empty">Ставок пока нет</div>'
  if (layout === 'a') {
    const rows = bids.map(([name, value], i) => `<li><small>${String(i+1).padStart(2,'0')}</small><span>${name}</span><strong>${value}</strong></li>`).join('')
    return heading + clock + `<div class="auction-split host-event">${price}<section class="bid-history"><h4>Ход торгов</h4>${rows ? `<ol>${rows}</ol>` : '<small>Ставок пока нет</small>'}</section></div>`
  }
  if (layout === 'b') return heading + `<div class="bid-banner"><div><small>${label}</small><b>${amount} очков</b></div><span>${leader}</span></div><h3 class="event-sub">Ход торгов</h3><div class="bid-steps">${bids.length ? bids.map(([name,value])=>`<div><small>${name}</small><strong>${value}</strong></div>`).join('') : '<small>Здесь появится первая ставка</small>'}</div>` + clock
  return heading + `<div class="bid-focus"><small>${label}</small><strong>${amount}</strong><p>${leader}</p></div><div class="bid-footer"><div><h3>История ставок</h3>${ledger}</div>${clock}</div>`
}

function showCatAnswerClock(board) {
  const progress = board.querySelector('progress')
  const seconds = board.querySelector('[data-seconds]')
  function render(remaining) {
    progress.value = remaining
    seconds.textContent = '0:' + String(Math.ceil(remaining)).padStart(2, '0')
  }
  if (query.has('frame')) { render(6); return }
  let tick
  function start() {
    cancelAnimationFrame(tick)
    const deadline = performance.now() + 10000
    function update(now) {
      const remaining = Math.max(0, (deadline - now) / 1000)
      render(remaining)
      if (remaining > 0) tick = requestAnimationFrame(update)
    }
    update(performance.now())
  }
  const replay = document.querySelector('#replay')
  replay.textContent = 'Повторить отсчёт'
  replay.hidden = false
  replay.addEventListener('click', start)
  start()
}

function standings(final) {
  const names = ['Анна', 'Маша', 'Илья', 'Павел', 'Лена', 'Олег', 'Даша', 'Марк']
  const totals = final ? [2400, 1800, 1400, 900, 700, 400, 200, 0] : [800, 600, 500, 300, 200, 100, 0, 0]
  const changes = final ? [400, 300, -200, 200, 100, -100, 0, 0] : totals
  const signed = n => n > 0 ? '+' + n : String(n)
  const peaks = [800, 900, 500, 500, 200, 300, 0, 0]
  const lastChange = [300, -300, 100, -200, 200, -200, 0, 0]
  function roundProgress(i) {
    const color = lastChange[i] > 0 ? 'positive' : lastChange[i] < 0 ? 'negative' : 'neutral'
    return `<div class="round-progress ${color}"><b>${signed(changes[i])}</b><progress value="${totals[i]}" max="${Math.max(1,peaks[i])}" aria-label="Счёт относительно личного максимума"></progress><small>${totals[i]} / ${peaks[i]}</small></div>`
  }
  const podium = final ? '<div class="leaders">' + names.slice(0,3).map((name,i) =>
    `<div><small>${i+1} место</small><strong>${name}</strong><b>${totals[i]} очков</b><small>Финал · ${signed(changes[i])}</small></div>`).join('') + '</div>' : ''
  return podium + `<table class="standings"><thead><tr><th>Место</th><th>Игрок</th><th>${final ? 'Финал' : 'За раунд'}</th><th>Общий счёт</th></tr></thead><tbody>${names.map((name,i) =>
    final && i < 3 ? '' : `<tr><td>${totals.indexOf(totals[i])+1}</td><th>${name}</th><td>${final ? signed(changes[i]) : roundProgress(i)}</td><td>${totals[i]}</td></tr>`).join('')}</tbody></table>`
}

function showPhase(display) {
  display.classList.add('phase-preview')
  display.querySelector('[data-status]').textContent = phaseNames[scene]
  const board = display.querySelector('.game-board')
  const score = [800, 500, 600, 300, 200, 100, 0, 0]
  const seats = display.querySelectorAll('.round-roster li')
  seats.forEach((seat, i) => { seat.querySelector('b').textContent = String(score[i]) })
  if (scene === 'choose' || scene === 'cat') seats[0].classList.add('selected')
  if (scene === 'waiting' || scene === 'choose') {
    board.querySelector('.game-panel-head').insertAdjacentHTML('beforeend','<small>0 / 20 сыграно</small>')
  } else {
    board.setAttribute('aria-label', phaseNames[scene])
    const eventLayout = query.get('layout')
    if (['cat','auction','bids'].includes(scene) && ['a','b','c'].includes(eventLayout)) {
      board.classList.add('event-option')
      board.innerHTML = eventOption(scene, eventLayout)
      if (scene === 'cat' && eventLayout === 'c' && ['assigned','answer'].includes(query.get('step'))) {
        const answering = query.get('step') === 'answer'
        display.querySelector('[data-status]').textContent = answering ? 'Отвечает Маша' : 'Вопрос передан Маше'
        seats[0].classList.remove('selected')
        seats[players.indexOf('Маша')].classList.add('selected')
        if (answering) showCatAnswerClock(board)
      }
    } else {
      board.innerHTML = phaseContent(scene)
    }
  }
  if (scene.startsWith('final-')) display.querySelector('h1').textContent = 'Финал'
  if (scene === 'buzz') {
    display.querySelector('.game-roster').innerHTML = '<h2>Порядок сигналов</h2><ol class="signal-list"><li><b>1　Анна</b><small>Первая</small></li><li><b>2　Маша</b><small>+0,18 с</small></li><li><b>3　Илья</b><small>+0,42 с</small></li></ol>'
  }
  if (scene === 'speak' || scene === 'final-themes') seats[0].classList.add('selected')
  if (scene === 'summary' || scene === 'results') {
    display.querySelector('h1').textContent = phaseNames[scene]
    display.querySelector('.opening-pill').remove()
    display.querySelector('.game-roster').remove()
    board.parentElement.classList.add('standings-layout')
  }
  if (!query.has('frame')) {
    const controls = document.querySelector('.preview-controls')
    controls.querySelector('a').href = '../index.html#section-6'
    controls.hidden = false
  }
}

function showBoard() {
  preview.className = 'playing-surface board-preview'
  preview.innerHTML = `
    <section class="round-game display-round" data-variant="${variant}">
      <div class="round-title">
        <div><small>Вечер викторин</small><h1>Раунд 1 из 3</h1></div>
        <div class="opening-pill"><i aria-hidden="true"></i><strong data-status></strong><small data-progress></small></div>
      </div>
      <div class="columns round-columns">
        <aside class="game-roster" aria-label="Игроки и очки">
          <h2>Игроки <small>${players.length}</small></h2>
          <ol class="players round-roster">${players.map(name => `<li><span>${name}</span><b>0</b></li>`).join('')}</ol>
        </aside>
        <section class="game-board" aria-label="Игровое поле">
          <div class="game-panel-head"><h2>Игровое поле</h2>
            <div class="opening-inline"><span data-status></span><small data-progress></small></div>
          </div>
          <div class="opening-meter" aria-hidden="true">${prices.map(() => '<i></i>').join('')}</div>
          <div class="board-stage">
            <div class="board-matrix" inert>
              ${topics.map(topic => `<div class="game-row">
                <strong>${topic}</strong>
                ${prices.map(price => variant === 'a'
                  ? `<button type="button" class="wave-price">${price}</button>`
                  : `<span class="cell"><span>${price}</span></span>`).join('')}
              </div>`).join('')}
            </div>
            ${variant === 'c' ? `<div class="board-curtain">
              <div class="curtain-card">
                <span class="waiting-mark">${icon('board')}</span>
                <div><strong>Открываем игровое поле</strong><small>4 темы · 20 вопросов</small></div>
              </div>
            </div>` : ''}
          </div>
        </section>
      </div>
      <p class="sr-only" role="status"></p>
    </section>`

  const display = preview.querySelector('.display-round')
  if (Object.hasOwn(phaseNames, scene)) {
    showPhase(display)
    return
  }
  const rows = [...display.querySelectorAll('.game-row')]
  const meter = [...display.querySelectorAll('.opening-meter i')]
  const total = stepCounts[variant]

  function renderStep(step, finished = false) {
    display.classList.toggle('is-open', finished)
    display.classList.toggle('is-opening', !finished)
    const status = finished ? 'Ожидаем разрешения ведущего' : 'Открываем игровое поле'
    display.querySelectorAll('[data-status]').forEach(element => { element.textContent = status })
    display.querySelectorAll('[data-progress]').forEach(element => {
      element.textContent = !finished && progressLabel[variant] ? progressLabel[variant](step, total) : ''
    })
    display.querySelector('.sr-only').textContent = status
    rows.forEach((row, rowIndex) => {
      row.classList.toggle('is-pending', variant === 'a' && rowIndex >= step)
      row.querySelectorAll('.cell, .wave-price').forEach((cell, column) => {
        cell.classList.toggle('is-pending', variant === 'a' && waveStart + rowIndex + column > step || variant === 'b' && column >= step)
      })
    })
    meter.forEach((segment, index) => segment.classList.toggle('lit', index < step))
  }

  function play() {
    clearTimeout(nextStep)
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) {
      renderStep(total, true)
      return
    }
    let step = 0
    function advance() {
      step++
      renderStep(step)
      if (step === total) {
        nextStep = setTimeout(() => renderStep(total, true), variant === 'c' ? 950 : 520)
        return
      }
      const delay = variant !== 'a' ? 280 : step === topics.length ? 440 : step < waveStart ? 200 : 140
      nextStep = setTimeout(advance, delay)
    }
    display.classList.add('resetting')
    renderStep(step)
    void display.offsetWidth
    display.classList.remove('resetting')
    nextStep = setTimeout(advance, 240)
  }

  if (query.get('frame') === 'mid') {
    display.classList.add('resetting')
    renderStep({ a: waveStart + 3, b: 3, c: 0 }[variant])
    return
  }
  const replay = document.querySelector('#replay')
  replay.hidden = false
  replay.addEventListener('click', play)
  document.querySelector('.preview-controls').hidden = false
  play()
}

if (scene === 'board' || Object.hasOwn(phaseNames, scene)) showBoard()
else if (['intro','themes','complete','next'].includes(scene)) showAnnouncement(scene === 'themes')
else showLobby()
