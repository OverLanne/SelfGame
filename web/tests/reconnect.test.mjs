import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { chromium, devices } from 'playwright-core'

async function serveAsset(route, asset) {
  const body = await readFile(new URL('../dist' + asset, import.meta.url))
  return route.fulfill({ body, contentType: asset.endsWith('.js') ? 'text/javascript' :
    asset.endsWith('.css') ? 'text/css' : asset.endsWith('.html') ? 'text/html' : 'image/png' })
}

async function serveHost(page, home) {
  await page.route('http://localhost/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/v1/host/network') return route.fulfill({ json: { origin: null } })
    if (path === '/api/v1/host/home') return route.fulfill({ json: home })
    return serveAsset(route, path === '/' ? '/index.html' : path)
  })
}

test('Серверный прогресс отменяет таймер передачи ZIP, даже если браузер пропустил окончание отправки', { timeout: 10000 }, async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  page.setDefaultTimeout(3000)
  const home = {
    role: 'host', roomId: 'room', hostName: 'Ведущий', players: [], game: null, packName: '', revision: 1,
  }
  await serveHost(page, home)
  await page.addInitScript(() => {
    const schedule = window.setTimeout.bind(window)
    window.setTimeout = (fn, delay, ...args) => schedule(fn, delay === 35000 ? 750 : delay, ...args)
    const send = XMLHttpRequest.prototype.send
    XMLHttpRequest.prototype.send = function (body) {
      if (body instanceof File) {
        this.upload.onload = null
        this.upload.onprogress = null
      }
      return send.call(this, body)
    }
  })
  const ready = Promise.withResolvers()
  const preparing = Promise.withResolvers()
  const foreign = Promise.withResolvers()
  const complete = Promise.withResolvers()
  t.after(() => complete.resolve())
  await page.routeWebSocket('**/live?*', socket => {
    const snapshot = payload => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload }))
    snapshot(home)
    ready.resolve(socket)
  })
  await page.route('**/api/v1/rooms', async route => {
    const socket = await ready.promise
    const importOperationId = route.request().headers()['x-selfgame-import']
    socket.send(JSON.stringify({
      v: 1, kind: 'snapshot', payload: { ...home, revision: 2,
        importOperationId: 'c937153b-9a05-480e-a3a3-f10d4301708b', importProgress: [76, null, null] },
    }))
    await foreign.promise
    socket.send(JSON.stringify({
      v: 1, kind: 'snapshot', payload: { ...home, revision: 3, importOperationId, importProgress: [77, null, null] },
    }))
    preparing.resolve()
    await complete.promise
    return route.fulfill({ status: 201, json: { ...home, packName: 'Готовый пак', revision: 4 } })
  })
  await page.goto('http://localhost/')
  await page.getByRole('heading', { name: 'Игровой пак', exact: true }).waitFor()
  await page.locator('input[type=file]').setInputFiles({
    name: 'pack.zip', mimeType: 'application/zip', buffer: Buffer.from('fixture'),
  })
  await page.waitForTimeout(100)
  assert.equal(await page.locator('.upload-ticket').getByText('76%', { exact: true }).isVisible(), false)
  foreign.resolve()
  await preparing.promise
  await page.locator('.upload-ticket').getByText('77%', { exact: true }).waitFor()
  // Let the upload inactivity timer expire while the server holds its response.
  await page.waitForTimeout(950)
  assert.equal(await page.locator('.upload-ticket').getByText('77%', { exact: true }).isVisible(), true)
  complete.resolve()
  await page.getByRole('heading', { name: 'Готовый пак', exact: true }).waitFor()
})

test('Игрок возвращается в лобби после потери сети при первом входе и при ошибочном offline', { timeout: 30_000 }, async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage(devices['Pixel 7'])
    page.setDefaultTimeout(5000)
    // Simulate a phone that can still reach the LAN while its connectivity flag is false.
    await page.addInitScript(() => {
      window.reportNetwork = online => {
        Object.defineProperty(navigator, 'onLine', { configurable: true, value: online })
        window.dispatchEvent(new Event(online ? 'online' : 'offline'))
      }
      window.reportNetwork(false)
    })
    const snapshot = {
      roomId: 'abcd', hostName: 'Ведущий', revision: 1, role: 'player', playerId: 'id',
      game: null, packName: 'Тест', players: [{ id: 'id', name: 'Игрок', connected: true, seat: 0 }], playerLimit: 10,
    }
    let requests = 0
    let sockets = 0
    const origin = 'http://localhost'
    await page.route(origin + '/**', async route => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/v1/rooms/abcd/state') {
        requests++
        return requests === 1 ? route.abort('internetdisconnected') : route.fulfill({ json: snapshot })
      }
      const asset = path === '/join/abcd' ? '/index.html' : path
      return serveAsset(route, asset)
    })
    await page.routeWebSocket('**/live?*', socket => {
      sockets++
      socket.send(JSON.stringify({ v: 1, kind: 'snapshot', revision: 1, payload: snapshot }))
    })
    await page.goto(origin + '/join/abcd')
    const retry = page.getByRole('button', { name: 'Повторить подключение' })
    await retry.waitFor()
    await page.evaluate(() => window.reportNetwork(true))
    await page.locator('.player-lobby-status .ready').waitFor()
    assert.equal(requests, 2)
    assert.equal(sockets, 1)

    await page.evaluate(() => window.reportNetwork(false))
    await page.getByText('Ожидаем подключения к сети.').waitFor()
    const retryToast = page.locator('.toast-region-top .ui-toast').filter({ has: retry })
    assert.ok((await retryToast.boundingBox()).y < 90)
    await retry.click()
    await page.locator('.player-lobby-status .ready').waitFor()
    assert.equal(requests, 3)
    assert.equal(sockets, 2)
    assert.equal(await page.locator('.player-identity strong').innerText(), 'Игрок')
  } finally {
    await browser.close()
  }
})

test('Первое открытие ведущего из фона работает в локальной сети без интернета', { timeout: 15_000 }, async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage(devices['Pixel 7'])
    page.setDefaultTimeout(5000)
    await page.addInitScript(() => {
      Object.defineProperty(document, 'hidden', { value: true, configurable: true })
      Object.defineProperty(navigator, 'onLine', { value: false })
    })
    const home = {
      role: 'host', roomId: 'room', hostName: 'Ведущий', players: [], game: null, packName: '', revision: 1,
    }
    let reads = 0
    await page.route('http://localhost/**', async route => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/v1/host/network') return route.fulfill({ json: { origin: null } })
      if (path === '/api/v1/host/home') {
        reads++
        return route.fulfill({ json: home })
      }
      const asset = path === '/' ? '/index.html' : path
      return serveAsset(route, asset)
    })
    await page.routeWebSocket('**/live?*', socket =>
      socket.send(JSON.stringify({ v: 1, kind: 'snapshot', revision: 1, payload: home })))
    await page.goto('http://localhost/')
    await page.getByRole('heading', { name: 'Ведущий', exact: true }).waitFor()
    assert.equal(reads, 0)
    await page.evaluate(() => {
      Object.defineProperty(document, 'hidden', { value: false })
      document.dispatchEvent(new Event('visibilitychange'))
    })
    await page.getByRole('heading', { name: 'Игровой пак', exact: true }).waitFor()
    assert.equal(reads, 1)
  } finally {
    await browser.close()
  }
})

test('Отказ сервера разблокирует сигнал, повтор состояния не откатывает таймер', { timeout: 15000 }, async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage(devices['Pixel 7'])
    page.setDefaultTimeout(3000)
    const game = {
      phase: 'buzz', phaseId: 'phase', remainingMs: 15000, canBuzz: true,
      settings: { buzz: 15, answer: 10, read: 8 }, scores: { one: 0 }, round: 1, rounds: 1,
      question: { prompt: 'Пример', points: 100, topic: 'Тема' }, participants: ['one'],
    }
    const snapshot = {
      roomId: 'abcd', role: 'player', revision: 1, playerId: 'one', game, packName: 'Тест',
      players: [{ id: 'one', name: 'Игрок', connected: true, seat: 0 }],
    }
    await page.route('http://localhost/**', route => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/v1/rooms/abcd/state') return route.fulfill({ json: snapshot })
      return serveAsset(route, path === '/join/abcd' ? '/index.html' : path)
    })
    const attempts = []
    await page.routeWebSocket('**/live?*', socket => {
      const sync = () => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: snapshot }))
      socket.onMessage(text => {
        const message = JSON.parse(text)
        if (message.type !== 'buzz.press') return
        attempts.push(message.id)
        if (attempts.length === 2) return // Lose the response, then retry with the same command ID.
        game.remainingMs = 0
        sync()
        socket.send(JSON.stringify({ v: 1, kind: 'error', code: 'ROOM_STORAGE_UNAVAILABLE', id: message.id }))
      })
      sync()
    })
    await page.goto('http://localhost/join/abcd')
    const signal = page.locator('.player-signal-button:enabled')
    await signal.click()
    await page.getByText(/Сервер не подтвердил сохранение/).waitFor()
    await signal.waitFor()
    await page.keyboard.press('Space')
    await page.getByText(/Сервер ещё не подтвердил действие/).waitFor({ timeout: 7500 })
    await signal.click()
    await signal.waitFor()
    assert.equal(attempts.length, 3)
    assert.equal(attempts[2], attempts[1])
  } finally {
    await browser.close()
  }
})

test('Повторное закрытие комнаты останавливает автоподключение ведущего до ручного повтора', { timeout: 15000 }, async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage()
    page.setDefaultTimeout(3000)
    const home = {
      role: 'host', roomId: 'room', hostName: 'Ведущий', players: [], game: null, packName: '', revision: 1,
    }
    let sockets = 0
    const restored = Promise.withResolvers()
    await serveHost(page, home)
    await page.routeWebSocket('**/live?*', socket => {
      sockets++
      if (sockets <= 2) return socket.close({ code: 4002 })
      socket.onMessage(text => {
        if (JSON.parse(text).kind === 'ping') restored.resolve()
      })
      socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: home }))
    })
    await page.goto('http://localhost/')
    const retry = page.getByRole('button', { name: 'Повторить подключение' })
    await retry.waitFor()
    assert.equal(sockets, 2)
    await retry.click()
    await page.locator('.upload-panel').waitFor()
    await restored.promise
    assert.equal(sockets, 3)
  } finally {
    await browser.close()
  }
})

test('Викторина открывает ответ и пояснение ведущему при публикации и после перезагрузки', { timeout: 15000 }, async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage()
    page.setDefaultTimeout(3000)
    const game = {
      phase: 'review', phaseId: 'review', remainingMs: null, publicAnswer: false,
      settings: {}, scores: {}, round: 1, rounds: 1, participants: [],
      question: {
        prompt: 'Сколько минут в двух часах?', points: 100, topic: 'Время',
        options: ['60', '120'], answer: '120', explanation: 'В часе 60 минут.',
      },
    }
    const home = {
      role: 'host', roomId: 'room', hostName: 'Ведущий', players: [], game, packName: 'Тест', revision: 1,
    }
    await serveHost(page, home)
    let publish
    await page.routeWebSocket('**/live?*', socket => {
      publish = () => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: home }))
      publish()
    })
    await page.goto('http://localhost/')
    const answer = page.locator('.answer-private strong')
    const note = page.locator('.answer-private .answer-explanation')
    await page.locator('button.inline-icon:enabled').filter({ hasText: 'Показать ответ' }).waitFor()
    assert.equal(await answer.innerText(), 'Скрыт')
    assert.equal(await note.count(), 0)
    game.publicAnswer = true
    home.revision++
    publish()
    await page.locator('.published-answer').waitFor()
    assert.equal(await answer.innerText(), '120')
    assert.equal(await note.innerText(), game.question.explanation)
    await page.reload()
    assert.equal(await answer.innerText(), '120')
    assert.equal(await note.innerText(), game.question.explanation)
  } finally {
    await browser.close()
  }
})

test('Фрагмент аудио не зацикливает перемотку и запускается после исправления источника', { timeout: 15000 }, async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage()
    page.setDefaultTimeout(3000)
    const game = {
      phase: 'review', phaseId: 'review', remainingMs: null, publicAnswer: true,
      settings: {}, scores: {}, round: 1, rounds: 1, participants: [],
      question: {
        prompt: 'Сколько минут в двух часах?', points: 100, topic: 'Время',
        answer: '120', answerPhoto: 'sample', answerMime: 'audio/wav', answerClip: { startMs: 300, endMs: 900 },
      },
    }
    const home = {
      role: 'host', roomId: 'room', hostName: 'Ведущий', players: [], game, packName: 'Тест', revision: 1,
    }
    // Two seconds of silent 8-bit mono PCM at 8 kHz.
    const wav = Buffer.alloc(44 + 16000, 128)
    wav.write('RIFF', 0)
    wav.writeUInt32LE(wav.length - 8, 4)
    wav.write('WAVEfmt ', 8)
    wav.writeUInt32LE(16, 16)
    wav.writeUInt16LE(1, 20)
    wav.writeUInt16LE(1, 22)
    wav.writeUInt32LE(8000, 24)
    wav.writeUInt32LE(8000, 28)
    wav.writeUInt16LE(1, 32)
    wav.writeUInt16LE(8, 34)
    wav.write('data', 36)
    wav.writeUInt32LE(wav.length - 44, 40)
    let seekable = false
    await page.addInitScript(() => {
      window.seeks = 0
      document.addEventListener('seeking', event => {
        // Bound the test even if the player regresses to a seek loop.
        if (++window.seeks > 8) event.stopImmediatePropagation()
      }, true)
    })
    await serveHost(page, home)
    await page.route('**/media/sample?*', route => route.fulfill({
      body: wav, contentType: 'audio/wav', headers: seekable ? { 'Accept-Ranges': 'bytes' } : {},
    }))
    await page.routeWebSocket('**/live?*', socket =>
      socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: home })))
    await page.goto('http://localhost/')
    const retry = page.getByRole('button', { name: 'Повторить', exact: true })
    await retry.waitFor()
    assert.ok(await page.evaluate(() => window.seeks <= 2))
    seekable = true
    await retry.click()
    await page.waitForFunction(() => document.querySelector('audio')?.currentTime === 0.3)
    await page.locator('.host-answer .audio-controls button').click()
    await page.waitForFunction(() => {
      const audio = document.querySelector('audio')
      return audio?.paused && Math.abs(audio.currentTime - 0.9) < 0.01
    })
  } finally {
    await browser.close()
  }
})

test('В скрытой вкладке таймер не перерисовывается, при возврате учитывает прошедшее время', { timeout: 15000 }, async () => {
  const browser = await chromium.launch()
  try {
    const page = await browser.newPage(devices['Pixel 7'])
    page.setDefaultTimeout(3000)
    const snapshot = {
      roomId: 'abcd', role: 'player', revision: 1, playerId: 'one', packName: 'Тест',
      players: [{ id: 'one', name: 'Игрок', connected: true, seat: 0 }],
      game: {
        phase: 'buzz', phaseId: 'first', remainingMs: 15000, canBuzz: true,
        settings: { buzz: 15, answer: 10, read: 8 }, scores: { one: 0 }, round: 1, rounds: 1,
        question: { prompt: 'Пример', points: 100, topic: 'Тема' }, participants: ['one'],
      },
    }
    await page.route('http://localhost/**', route => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/v1/rooms/abcd/state') return route.fulfill({ json: snapshot })
      return serveAsset(route, path === '/join/abcd' ? '/index.html' : path)
    })
    await page.routeWebSocket('**/live?*', socket =>
      socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: snapshot })))
    await page.goto('http://localhost/join/abcd')
    await page.locator('.player-signal-button:enabled').waitFor()
    const progress = await page.evaluate(async () => {
      const bar = document.querySelector('.player-signal-ring')
      const read = () => parseFloat(bar.style.getPropertyValue('--remaining'))
      const visibility = hidden => {
        Object.defineProperty(document, 'hidden', { configurable: true, value: hidden })
        document.dispatchEvent(new Event('visibilitychange'))
      }
      visibility(true)
      await new Promise(requestAnimationFrame)
      const start = read()
      await new Promise(resolve => setTimeout(resolve, 450))
      const hidden = read()
      visibility(false)
      await new Promise(requestAnimationFrame)
      return { start, hidden, resumed: read() }
    })
    assert.equal(progress.hidden, progress.start)
    assert.ok(progress.resumed < progress.start - 2)
  } finally {
    await browser.close()
  }
})

for (const size of [3, 4, 5, 6, 7]) test('Шесть тем и ' + (6 * size) + ' ячеек доступны на коротком экране телефона', { timeout: 15000 }, async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage({ ...devices['Pixel 7'], viewport: { width: 320, height: 568 } })
  page.setDefaultTimeout(4000)
  const rows = Array.from({ length: 6 }, (_, i) => ({
    name: i < 2 ? 'Классическая музыка ' + i : 'Тема ' + i,
    cells: Array.from({ length: size }, (_, j) => ({ points: (j + 1) * 2000, used: false })),
  }))
  const snapshot = {
    roomId: 'abcd', role: 'player', revision: 1, playerId: 'one', packName: 'Пак',
    players: [{ id: 'one', name: 'Игрок', connected: true, seat: 0 }],
    game: {
      phase: 'field', phaseId: 'field', remainingMs: null, canChoose: true, chooser: 'one',
      settings: {}, scores: { one: 0 }, round: 20, rounds: 20, participants: ['one'],
      rows, roundQuestions: 6 * size, roundTopics: 6,
    },
  }
  await page.route('http://localhost/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/v1/rooms/abcd/state') return route.fulfill({ json: snapshot })
    return serveAsset(route, path === '/join/abcd' ? '/index.html' : path)
  })
  await page.routeWebSocket('**/live?*', socket =>
    socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: snapshot })))
  await page.goto('http://localhost/join/abcd')
  const cells = page.locator('.game-row button:enabled')
  await cells.nth(6 * size - 1).waitFor()
  const status = page.locator('.player-round-meta')
  await status.locator('.ready').waitFor()
  assert.equal(await status.locator('strong').innerText(), 'Игрок')
  assert.equal(await status.locator('small').innerText(), 'Раунд 20 из 20')
  assert.equal(await status.locator('b').innerText(), '0 очков')
  for (const [width, height] of [[320, 568], [375, 812], [412, 839]]) {
    await page.setViewportSize({ width, height })
    assert.equal(await cells.evaluateAll(buttons => buttons.every(button => {
      const box = button.getBoundingClientRect()
      return box.bottom <= innerHeight && box.right <= innerWidth && button.scrollWidth <= button.clientWidth
    })), true, width + ' × ' + height)
  }
})

test('Лобби приостанавливает смену тем в фоне и восстанавливает ровно один таймер', { timeout: 15000 }, async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage(devices['Pixel 7'])
  page.setDefaultTimeout(4000)
  await page.addInitScript(() => {
    const timers = new Set()
    const start = window.setInterval.bind(window)
    const stop = window.clearInterval.bind(window)
    window.setInterval = (fn, delay, ...args) => {
      const id = start(fn, delay, ...args)
      if (delay === 2000) timers.add(id)
      return id
    }
    window.clearInterval = id => { timers.delete(id); stop(id) }
    window.themeTimers = async hidden => {
      Object.defineProperty(document, 'hidden', { configurable: true, value: hidden })
      document.dispatchEvent(new Event('visibilitychange'))
      await new Promise(requestAnimationFrame)
      return timers.size
    }
  })
  const snapshot = {
    roomId: 'abcd', role: 'player', revision: 1, playerId: 'one', packName: 'Пак',
    packTopics: ['Кино', 'Музыка'], hostName: 'Ведущий', game: null,
    players: [{ id: 'one', name: 'Игрок', connected: true, seat: 0 }],
  }
  await page.route('http://localhost/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/v1/rooms/abcd/state') return route.fulfill({ json: snapshot })
    return serveAsset(route, path === '/join/abcd' ? '/index.html' : path)
  })
  await page.routeWebSocket('**/live?*', socket =>
    socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: snapshot })))
  await page.goto('http://localhost/join/abcd')
  await page.locator('.player-lobby-theme').waitFor()
  for (let i = 0; i < 3; i++) {
    assert.equal(await page.evaluate(() => window.themeTimers(true)), 0)
    assert.equal(await page.evaluate(() => window.themeTimers(false)), 1)
  }
})

test('Заставка, торги и вопрос меняются без повторного показа, счёт на пьедестале останавливается', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'no-preference' })
  page.setDefaultTimeout(4000)
  const players = ['Анна', 'Илья', 'Лиза', 'Олег'].map((name, seat) => ({ id: String(seat), seat, name, connected: true }))
  const base = {
    settings: { prepare: 3, read: 8, answer: 10, buzz: 10, penalty: true },
    round: 1, rounds: 1, participants: players.map(p => p.id), chooser: '0',
    scores: { 0: 1200, 1: 900, 2: 500, 3: -100 },
  }
  const home = {
    role: 'host', roomId: 'room', packName: 'Музыка', hostName: 'Ведущий', players, revision: 1,
    game: { ...base, phase: 'preparing', phaseId: 'intro', remainingMs: 3000,
      specialIntro: { kind: 'auction', topic: 'Музыка', points: 100, recipient: null } },
  }
  let socket
  let advanceCount = 0
  await serveHost(page, home)
  await page.routeWebSocket('**/live?*', ws => {
    socket = ws
    ws.onMessage(message => {
      if (JSON.parse(message).type === 'phase.advance') advanceCount++
    })
  })
  await page.goto('http://localhost/')
  await page.locator('.special-intro').getByText('Стартовая цена').waitFor()
  const show = (phase, data) => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: {
    ...home, revision: ++home.revision, game: { ...base, phase, phaseId: phase, remainingMs: null, ...data },
  } }))
  show('round')
  await page.getByRole('heading', { name:'Раунд 1', exact:true }).waitFor()
  const pause = page.getByRole('button', { name:'Пауза', exact:false })
  await pause.focus()
  assert.equal(await page.evaluate(() => document.activeElement.dispatchEvent(
    new KeyboardEvent('keydown', { key:'ArrowRight', bubbles:true, cancelable:true }),
  )), true)
  assert.equal(await page.evaluate(() => document.body.dispatchEvent(
    new KeyboardEvent('keydown', { key:'a', bubbles:true, cancelable:true }),
  )), true)
  assert.equal(advanceCount, 0)
  await pause.blur()
  assert.equal(await page.evaluate(() => document.body.dispatchEvent(
    new KeyboardEvent('keydown', { key:'ArrowRight', bubbles:true, cancelable:true }),
  )), false)
  show('auction', { remainingMs: 10000, event: { topic: 'Музыка', points: 100, bids: [] } })
  await page.locator('.auction-body').waitFor()
  assert.equal(await page.locator('.special-intro').count(), 0)
  show('reading', { remainingMs: 8000, readingRecipient: '0', auctionResult: { winner: '0', points: 600 },
    question: { prompt: 'Сколько струн у скрипки?', topic: 'Музыка', points: 600, specialKind: 'auction', answer: 'Четыре' } })
  await page.locator('main[data-special="auction"] .question-meta .event-mark').getByText('Аукцион').waitFor()
  await page.getByRole('button', { name: 'К ответу', exact: true }).waitFor()
  show('finished')
  await page.locator('.podium').waitFor()
  const totals = () => page.locator('.podium-label b span, .result-table td:last-child b').allTextContents()
  await page.waitForFunction(() => document.querySelector('.rank-1 .podium-label b span')?.textContent === '1200')
  assert.deepEqual(await totals(), ['1200', '900', '500', '-100'])
  assert.equal(await page.locator('main').getAttribute('data-special'), null)
  show('finished')
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))))
  assert.deepEqual(await totals(), ['1200', '900', '500', '-100'])
})

test('Ведущий сохраняет скрытый ответ при переходе фаз и получает обычный вид на следующем вопросе', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  page.setDefaultTimeout(4000)
  const question = { prompt:'Первый вопрос', answer:'Первый ответ', topic:'Тест', points:100 }
  const game = {
    phase:'reading', phaseId:'reading', round:1, rounds:1,
    boardPosition:{ row:0, column:0, count:2 }, remainingMs:8000, question,
    settings:{ read:8, buzz:10, answer:10 }, scores:{},
  }
  const home = { role:'host', roomId:'room', packName:'Тест', hostName:'Ведущий', players:[], revision:1, game }
  let socket
  await serveHost(page, home)
  await page.routeWebSocket('**/live?*', ws => { socket = ws })
  await page.goto('http://localhost/')
  const send = payload => socket.send(JSON.stringify({ v:1, kind:'snapshot', payload:{
    ...home, revision:++home.revision, game:{ ...game, ...payload },
  } }))
  const answer = page.locator('.host-answer')
  await answer.getByText('Первый ответ', { exact:true }).waitFor()
  await answer.getByRole('button', { name:'Скрыть ответ у ведущего' }).click()
  send({ phase:'buzz', phaseId:'buzz' })
  await page.getByRole('progressbar', { name:'До конца приёма сигналов' }).waitFor()
  await answer.getByText('Скрыт', { exact:true }).waitFor()
  assert.equal(await answer.getByText('Первый ответ', { exact:true }).count(), 0)
  send({ phaseId:'next', boardPosition:{ ...game.boardPosition, column:1 },
    question:{ ...question, prompt:'Второй вопрос', answer:'Второй ответ' } })
  await answer.getByText('Второй ответ', { exact:true }).waitFor()
})

async function openWarmupSettings(browser, context) {
  const page = await browser.newPage(context)
  page.setDefaultTimeout(4000)
  const home = {
    role:'host', roomId:'room', packName:'Тест', hostName:'Ведущий', players:[], revision:1,
    game:{
      phase:'lobby', phaseId:'lobby', round:1, rounds:1, eventCapacity:20, roundQuestions:20,
      settings:{ prepare:3, read:8, buzz:10, answer:10, cats:0, auctions:0, riskFree:0, finalEnabled:true },
      warmupTopics:[
        { id:'free-a', name:'Кино', counts:[10,3,3] },
        { id:'free-b', name:'Музыка', counts:[3,3,3], doublePoints:true },
        { id:'board', name:'Города и достопримечательности разных стран', counts:[3,3,3], round:1, replacementIndices:[0,1] },
      ],
    },
  }
  await serveHost(page, home)
  await page.route('**/api/v1/host/network', route => route.fulfill({ json:{ origin:'http://localhost' } }))
  const sent = []
  await page.routeWebSocket('**/live?*', ws => {
    ws.onMessage(message => sent.push(JSON.parse(message)))
    ws.send(JSON.stringify({ v:1, kind:'snapshot', payload:home }))
  })
  await page.goto('http://localhost/')
  await page.getByRole('button', { name:'Настройки лобби' }).click()
  await page.getByText('Разминка и финал', { exact:true }).click()
  await page.getByRole('switch', { name:'Провести разминку' }).click()
  return { page, sent }
}

test('Тему с поля можно сохранить для разминки только после подтверждения свободной замены', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const { page, sent } = await openWarmupSettings(browser)
  const topic = page.getByLabel('Тема разминки', { exact:true })
  await topic.selectOption('board')
  const save = page.getByRole('button', { name:'Сохранить', exact:true })
  assert.ok(await save.isDisabled())
  await page.getByLabel('Тема на замену').selectOption('free-b')
  await page.getByText('На её место встанет «Музыка».', { exact:false }).waitFor()
  await page.getByRole('button', { name:'Подтвердить замену темы' }).click()
  assert.ok(await save.isEnabled())
  await page.getByRole('button', { name:'Подробная настройка' }).click()
  await page.getByRole('button', { name:'Тема', exact:true }).click()
  await page.getByText('Замена подтверждена.', { exact:false }).waitFor()
  await page.getByRole('button', { name:'Применить', exact:true }).click()
  await save.click()
  await page.getByRole('dialog').waitFor({ state:'hidden' })
  const command = sent.find(message => message.type === 'room.settings')
  assert.deepEqual(command?.payload.warmup, { enabled:true, topic:'board', counts:[3,3,3], replacement:'free-b' })
})

test('Дорожка сохраняет положение окна и кнопок на телефоне, состав анимируется и сохраняется', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  for (const width of [320, 360, 390]) {
    const { page, sent } = await openWarmupSettings(browser, {
      ...devices['iPhone 13'], viewport:{ width, height:640 },
      reducedMotion:width === 320 ? 'no-preference' : 'reduce',
    })
    const dialog = page.getByRole('dialog')
    const button = name => dialog.getByRole('button', { name, exact:true })
    const geometry = () => dialog.evaluate(dialog => {
      const { x, y, width, height } = dialog.getBoundingClientRect()
      const footer = dialog.querySelector('.host-actions').getBoundingClientRect()
      return { x, y, width, height, footerY:footer.y, scrollY:window.scrollY }
    })
    const initial = await geometry()
    if (width === 320) {
      await button('К разделам настроек').click()
      await dialog.getByText('Особые события', { exact:true }).click()
      await dialog.getByText('Победитель торгов отвечает за свою ставку.', { exact:false }).waitFor()
      assert.equal(await dialog.getByRole('tooltip').count(), 0)
      await button('К разделам настроек').click()
      await dialog.getByText('Разминка и финал', { exact:true }).click()
    }
    await button('К раундам →').click()
    await dialog.getByRole('heading', { name:'Основные раунды' }).waitFor()
    assert.deepEqual(await geometry(), initial)
    await button('К финалу →').click()
    await dialog.getByRole('switch', { name:'Провести финал' }).uncheck()
    assert.deepEqual(await geometry(), initial)
    await button('← К раундам').click()
    await button('Разминка').click()
    await dialog.getByLabel('Тема разминки').selectOption('board')
    await dialog.getByLabel('Тема на замену').selectOption('free-b')
    assert.deepEqual(await geometry(), initial)
    await button('Подтвердить замену темы').click()
    await button('Подробная настройка').click()
    assert.equal(await button('Состав').getAttribute('aria-pressed'), 'true')
    assert.deepEqual(await geometry(), initial)
    await button('Тема').click()
    await dialog.getByLabel('Тема разминки').selectOption('free-a')
    await button('Состав').click()
    const grid = dialog.locator('.warmup-question-grid svg')
    const picker = dialog.getByRole('group', { name:'Лёгкие', exact:true })
    assert.equal(await picker.getByRole('button').count(), 11)
    assert.equal(await picker.evaluate(el => el.scrollLeft), 0)
    assert.equal(await picker.evaluate(el => getComputedStyle(el).scrollbarWidth), 'none')
    assert.equal(await grid.locator('rect').count(), 9)
    await button('Лёгкие · 4').click()
    if (width === 320) {
      await grid.locator('path').first().waitFor({ state:'attached' })
      await grid.locator('path').first().waitFor({ state:'detached' })
    }
    assert.equal(await grid.locator('rect').count(), 10)
    await page.waitForFunction(() => {
      const picker = document.querySelector('.warmup-quantity[aria-label="Лёгкие"]')
      const button = picker?.querySelector('[aria-pressed="true"]')
      return button && picker.scrollLeft > 0 &&
        Math.abs(button.offsetLeft - picker.scrollLeft + button.offsetWidth / 2 - picker.clientWidth / 2) <= 2
    })
    await button('Лёгкие · 4').press('End')
    assert.equal(await button('Лёгкие · 10').getAttribute('aria-pressed'), 'true')
    await dialog.getByText('16 вопросов', { exact:true }).waitFor()
    assert.deepEqual(await geometry(), initial)
    await button('Применить').click()
    await dialog.getByText('16 вопросов', { exact:true }).waitFor()
    assert.deepEqual(await geometry(), initial)
    await button('Сохранить').click()
    await dialog.waitFor({ state:'hidden' })
    const command = sent.find(message => message.type === 'room.settings')
    assert.deepEqual(command?.payload.warmup, { enabled:true, topic:'free-a', counts:[10,3,3], replacement:null })
    assert.equal(command?.payload.finalEnabled, false)
    await page.close()
  }
})

test('Шкала без видимой полосы прокручивается колесом и горизонтальным жестом', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const { page } = await openWarmupSettings(browser, { reducedMotion:'reduce' })
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Тема разминки').selectOption('free-a')
  await dialog.getByRole('button', { name:'Подробная настройка' }).click()
  const picker = dialog.getByRole('group', { name:'Лёгкие', exact:true })
  await picker.hover()
  const position = () => dialog.locator('.menu-content').evaluate(el => el.scrollTop)
  const before = await position()
  const selector = '.warmup-quantity[aria-label="Лёгкие"]'
  await page.mouse.wheel(0, 48)
  await page.waitForFunction(selector => document.querySelector(selector).scrollLeft >= 47, selector)
  const scrolled = await picker.evaluate(el => el.scrollLeft)
  await page.mouse.wheel(-30, 0)
  await page.waitForFunction(({selector, scrolled}) => document.querySelector(selector).scrollLeft < scrolled, { selector, scrolled })
  assert.equal(await position(), before)
  assert.equal(await picker.getByRole('button', { name:'Лёгкие · 3' }).getAttribute('aria-pressed'), 'true')
})

async function openDisplayScenario(t) {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'no-preference' })
  page.setDefaultTimeout(4000)
  const players = ['Анна', 'Илья'].map((name, seat) => ({ id: String(seat), seat, name, connected: true }))
  const base = {
    settings: { read: 8, answer: 10, buzz: 10, penalty: true }, scores: { 0: 1200, 1: 900 },
    round: 1, rounds: 1, played: 1, roundQuestions: 20, participants: ['0','1'],
    boardPosition: { row: 1, column: 2, count: 5 }, remainingMs: 8000,
  }
  const question = { topic: 'Музыка', prompt: 'Сколько струн у скрипки?', points: 600 }
  const snapshot = {
    roomId: 'abcd', role: 'display', revision: 1, hostName: 'Ведущий', players, packName: 'Тест',
    game: { ...base, phase: 'auction', phaseId: 'a', event: {
      topic: question.topic, points: 300, top: ['0',600], bids: [['1',300],['0',600]],
    } },
  }
  let socket
  await page.route('http://localhost/**', route => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/v1/rooms/abcd/state') return route.fulfill({ json: snapshot })
    return serveAsset(route, path === '/display/abcd' ? '/index.html' : path)
  })
  await page.routeWebSocket('**/live?*', ws => { socket = ws })
  await page.goto('http://localhost/display/abcd')
  await page.locator('.bid-history .nominated').getByText('Анна').waitFor()
  const show = (phase, data) => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: {
    ...snapshot, revision: ++snapshot.revision, game: { ...base, phase, phaseId: String(snapshot.revision), question, ...data },
  } }))
  return { page, show, base, question }
}

test('Общий экран показывает ставку, билет, оба вердикта и раскрывает ответ только после публикации', async t => {
  const { page, show, base, question } = await openDisplayScenario(t)
  show('reading', { auctionResult: { winner: '0', points: 600 } })
  await page.locator('.read-dial').waitFor()
  await page.locator('.display-deck').evaluate(async deck => {
    await Promise.all(deck.getAnimations({subtree:true}).map(animation=>animation.finished))
  })
  await page.locator('.round-side-panel .round-notes').getByText('Анна · 600 очков').waitFor()
  // Measure the entire transition, since only the intermediate narrow rail
  // used to push the deck down, never the final layout.
  await page.evaluate(() => {
    window.deckHeights = new Set()
    const sample = () => {
      const deck = document.querySelector('.display-deck')
      if (!deck) return
      window.deckHeights.add(deck.offsetHeight)
      requestAnimationFrame(sample)
    }
    sample()
  })
  const dial = await page.locator('.read-dial .clock-ring').boundingBox()
  const panel = await page.locator('.answer-rail').boundingBox()
  // The tick marks extend ten percent beyond the circle on every side.
  assert.ok(dial.x - dial.width * .1 >= panel.x && dial.x + dial.width * 1.1 <= panel.x + panel.width)
  assert.ok(dial.y - dial.height * .1 >= panel.y && dial.y + dial.height * 1.1 <= panel.y + panel.height)
  assert.equal(await page.locator('.deck-layers i').count(),4)
  assert.equal(await page.locator('.deck-index .current:nth-child(3)').count(),1)
  show('answer', { speaker:'1', remainingMs:null, settings:{...base.settings, unlimitedAnswer:true} })
  await page.locator('.answer-ticket .unlimited').waitFor()
  assert.equal(await page.locator('.meter').count(),0)
  show('buzz', { verdict:{player:'1',correct:false,delta:-600} })
  await page.locator('.answer-rail.wrong').waitFor()
  await page.locator('.answer-rail').waitFor({ state:'detached' })
  await page.locator('.game-panel-head [role=progressbar]').waitFor()
  show('answer', { speaker:'0' })
  await page.locator('.answer-ticket .meter').waitFor()
  await page.locator('.display-deck').evaluate(async deck => {
    await Promise.all(deck.getAnimations().map(a=>a.finished))
  })
  const verdict = {player:'0',correct:true,delta:600}
  show('review', { verdict })
  await page.locator('.answer-rail.right .seal').waitFor()
  await page.locator('.display-deck').evaluate(async deck => {
    await Promise.all(deck.getAnimations().map(a=>a.finished))
  })
  assert.equal(await page.locator('.solution').count(),0)
  show('review', { verdict, publicAnswer:true, question:{ ...question, answer:'Четыре' } })
  await page.locator('.solution').getByText('Четыре').waitFor()
  assert.equal(await page.locator('.answer-rail').count(),0)
  assert.equal(await page.evaluate(()=>window.deckHeights.size),1)
  assert.equal(await page.locator('.round-notes').getByText(question.prompt).count(),1)
  await page.locator('.deck-flight').waitFor({state:'detached'})
  const rows = ['Кино','Музыка','Наука','Спорт'].map((name,i) => ({
    name, cells: [100,200,300,400,500].map((points,j)=>({ points, used:i===1 && j===2 })),
  }))
  show('field', { rows, boardPosition:undefined, question:undefined })
  const spent = page.locator('.spent.just-played')
  await spent.waitFor()
  assert.equal(await spent.locator('.spent-price').textContent(), '300')
  assert.equal(await page.locator('.flight-row .dealt-solution').count(),1)
  assert.ok(await page.locator('.game-board').evaluate(panel =>
    panel.getAnimations().some(a=>a.effect.getKeyframes().some(frame=>frame.minHeight))))
  const mark = await spent.evaluate(async cell => {
    const stroke = cell.querySelector('path').getAnimations()[0]
    const delay = stroke.effect.getTiming().delay
    await Promise.all(cell.getAnimations({subtree:true}).map(animation=>animation.finished))
    return {delay, color:getComputedStyle(cell).color, price:getComputedStyle(cell.querySelector('.spent-price')).opacity}
  })
  assert.ok(mark.delay >= 1240)
  assert.equal(mark.color, 'rgb(128, 130, 149)')
  assert.equal(mark.price, '0')
  assert.equal(await page.locator('.deck-flight').count(),0)

  // Seek across the fan, its handoff to the lid and the teaser reveal.
  // A detached caption used to remain visible above the live teaser.
  show('preparing', {question:undefined, remainingMs:3000,
    specialIntro:{kind:'cat',topic:'Музыка',points:300}})
  const captions = await page.locator('.deck-flight').evaluate(layer => {
    const animations = layer.getAnimations({subtree:true})
    animations.forEach(a=>a.pause())
    return [800,1060,1100,1300,1530,1720].map(ms=>{
      animations.forEach(a=>{a.currentTime=ms})
      return [...layer.querySelectorAll('.flight-caption')].filter(label=>{
        for(let node=label;node!==layer;node=node.parentElement){
          if(Number(getComputedStyle(node).opacity)===0) return false
        }
        return true
      }).map(label=>label.firstChild.textContent)
    })
  })
  assert.deepEqual(captions,[['Музыка'],['Музыка'],[],[],[],[]])
})

test('Общий экран меняет вложение вместе с текстом ответа после сворачивания портрета', async t => {
  const { page, show, question } = await openDisplayScenario(t)
  await page.route('**/media/**', route => route.fulfill({
    contentType: 'image/svg+xml', body: '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"/>',
  }))
  const verdict = { player:'0', correct:true, delta:600 }
  const face = { ...question, promptPhoto:'prompt', promptMime:'image/png' }
  show('review', { verdict, question:face })
  await page.locator('.display-deck.right').waitFor()
  show('review', { verdict, publicAnswer:true, question:{
    ...face, answer:'Четыре', answerPhoto:'answer', answerMime:'image/png',
  } })
  const closing = page.locator('.display-deck:not(.right):has(.answer-rail.right)')
  await closing.waitFor()
  assert.match(await page.locator('.display-question-media img').getAttribute('src'), /media\/prompt/)
  await page.locator('.solution').getByText('Четыре').waitFor()
  assert.match(await page.locator('.display-question-media img').getAttribute('src'), /media\/answer/)
})

test('На широком коротком общем экране помещаются карточка, таймер и фото ответа', async t => {
  const { page, show, question } = await openDisplayScenario(t)
  await page.emulateMedia({ reducedMotion:'reduce' })
  await page.route('**/media/**', route => route.fulfill({
    contentType:'image/svg+xml',
    body:'<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="1600"><rect width="1200" height="1600" fill="blue"/></svg>',
  }))
  const face = { ...question, prompt:'Сколько месяцев в году имеют 28 дней?' }
  for (const viewport of [{ width:1536, height:820 }, { width:1920, height:730 }, { width:2560, height:900 }]) {
    await page.setViewportSize(viewport)
    show('reading', { question:face })
    await page.locator('.read-dial').waitFor()
    const deck = await page.locator('.display-deck').boundingBox()
    const paper = await page.locator('.deck-paper').boundingBox()
    const rail = await page.locator('.answer-rail').boundingBox()
    const footer = await page.locator('.deck-paper footer').boundingBox()
    const dialLabel = await page.locator('.read-dial > b').boundingBox()
    assert.ok(paper.y + paper.height <= deck.y + deck.height + 1)
    assert.ok(rail.y + rail.height <= deck.y + deck.height + 1)
    assert.ok(footer.y + footer.height <= paper.y + paper.height)
    assert.ok(dialLabel.y + dialLabel.height <= rail.y + rail.height)
    assert.ok(deck.y + deck.height <= viewport.height)
    show('buzz', { question:face })
    await page.locator('.game-panel-head [role=progressbar]').waitFor()
    const buzzFooter = await page.locator('.deck-paper footer').boundingBox()
    assert.ok(buzzFooter.y + buzzFooter.height <= viewport.height)
    show('review', { publicAnswer:true, question:{ ...face, answer:'Северный Ледовитый океан',
      answerPhoto:'answer', answerMime:'image/png' } })
    const image = page.locator('.display-question-media img')
    await image.waitFor()
    await image.evaluate(img => img.decode())
    const answerPhoto = await image.boundingBox()
    const card = await page.locator('.deck-paper').boundingBox()
    assert.ok(card.x + card.width <= answerPhoto.x)
    assert.ok(answerPhoto.y + answerPhoto.height <= viewport.height, JSON.stringify({ viewport, card, answerPhoto }))
  }
})

test('Панели общего экрана вмещают своё содержимое при смене этапов', async t => {
  const { page, show, base, question } = await openDisplayScenario(t)
  await page.emulateMedia({ reducedMotion:'reduce' })
  for (const viewport of [{ width:390, height:680 }, { width:1536, height:820 }]) {
    await page.setViewportSize(viewport)
    for (const [phase, patch, parts] of [
      ['preparing', { question:undefined }, ['.question-preparation strong']],
      ['cat', { question:undefined, event:{ topic:question.topic, points:100 } }, ['.cat-route', '.event-heading']],
      ['auction', { question:undefined, event:{ topic:question.topic, points:100, bids:[['0',200]] } }, ['.auction-split', '.phase-timer']],
      ['answer', { speaker:'0', remainingMs:8000 }, ['.answer-ticket .countdown', '.answer-ticket .coupon', '.deck-paper footer']],
      ['reading', {}, ['.read-dial > b', '.deck-paper footer']],
      ['reading', { paused:true }, ['.display-pause-card']],
      ['field', { question:undefined, rows:[{ name:'Кино', cells:[100,200,300,400,500].map(points=>({ points, used:false })) }] }, ['.game-row']],
    ]) {
      show(phase, { ...base, ...patch })
      await page.locator(parts[0]).waitFor()
      const bounds = await page.locator('.display-round .game-board').evaluate((panel, selectors) => {
        const outer = panel.getBoundingClientRect()
        return selectors.map(selector => {
          const el = panel.querySelector(selector)
          if (!el) return [selector, false]
          const inner = el.getBoundingClientRect()
          return [selector, inner.top >= outer.top - 1 && inner.bottom <= outer.bottom + 1 &&
            inner.left >= outer.left - 1 && inner.right <= outer.right + 1]
        })
      }, parts)
      assert.deepEqual(bounds, parts.map(selector => [selector,true]), `${phase} · ${viewport.width}px`)
    }
  }
})

test('Раздача следует за прокруткой и завершается при включении ограничения движения', async t => {
  const { page, show } = await openDisplayScenario(t)
  show('reading', {})
  const layer = page.locator('.deck-flight')
  await layer.evaluate(el => {
    el.getAnimations({subtree:true}).forEach(animation => animation.pause())
    document.body.style.minHeight = '200vh'
    window.scrollBy(0, 50)
  })
  await page.waitForFunction(() => document.querySelector('.deck-flight')?.getBoundingClientRect().top === -50)
  await page.emulateMedia({ reducedMotion:'reduce' })
  await layer.waitFor({state:'detached'})
  show('review', { publicAnswer:true, question:{ topic:'Музыка', prompt:'Вопрос', answer:'Ответ', points:600 } })
  await page.locator('.solution').waitFor()
  assert.equal(await layer.count(), 0)
})

test('Тизеры показывают цену поля отдельно от удвоенной награды', async t => {
  const { page, show } = await openDisplayScenario(t)
  for (const [kind, title, rule] of [
    ['double', 'Двойная цена', 'Новая цена · 600 очков'],
    ['risk', 'Вопрос без риска', /Верно \+600.*Ошибка 0/],
  ]) {
    show('preparing', {question:undefined, specialIntro:{kind,topic:'Музыка',points:600,recipient:'1'}})
    const intro = page.locator('.special-intro')
    await intro.getByText(title,{exact:true}).waitFor()
    assert.equal(await intro.locator('b').textContent(),'Музыка · 300 очков')
    await intro.getByText(rule).waitFor()
  }
})

test('Разминка собирает активные колоды по сложности и отмечает выбранную ячейку', async t => {
  const { page, show, question } = await openDisplayScenario(t)
  const warm = {round:0, boardPosition:{row:0,column:1,count:2}}
  const field = used => show('field',{...warm,question:undefined,boardPosition:undefined,
    rows:[{name:'Музыка',cells:[{difficulty:'easy',points:100,used:false},{difficulty:'hard',points:100,used}]}]})
  field(false)
  await page.locator('.warmup-deck:visible').first().waitFor()
  show('preparing',{...warm,question:undefined,remainingMs:3000})
  await page.locator('.flight-caption').getByText('100 очков').waitFor()
  assert.equal(await page.locator('.flight-row').count(),2)
  assert.match(await page.locator('.flight-caption').textContent(), /Сложные/)
  show('review',{...warm,publicAnswer:true,question:{...question,points:100,answer:'Четыре'}})
  await page.locator('.solution').waitFor()
  field(true)
  await page.locator('.warmup-deck [data-column="1"].just-played svg').waitFor()
  assert.equal(await page.locator('.flight-row .dealt-solution').count(),1)
})

test('Поле игрока и ведущего, смена хода и автоматическое раскрытие по таймеру', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const rows = ['Еда из ленты', 'На репите', 'В чате', 'Ещё одну катку'].map((name, i) => ({
    name, cells: Array.from({ length: 5 }, (_, j) => ({ points: 100 * (j + 1), used: i === 1 && j === 2 })),
  }))
  for (const role of ['player', 'host']) {
    const player = role === 'player'
    const page = await browser.newPage(player ? { ...devices['iPhone 13'], deviceScaleFactor: 1, viewport: { width: 390, height: 665 } } : {})
    page.setDefaultTimeout(4000)
    const snapshot = {
      roomId: 'abcd', role, revision: 1, playerId: player ? 'one' : undefined, packName: 'Вечер пятницы', hostName: 'Ведущий',
      players: [{ id: 'one', name: 'Аня', connected: true, seat: 0 }, { id: 'two', name: 'Макс', connected: true, seat: 1 }],
      game: {
        phase: 'field', phaseId: 'field', remainingMs: null, canChoose: true, chooser: 'one',
        settings: { read: 5, buzz: 10, answer: 10 }, scores: { one: 300, two: 0 }, round: 1, rounds: 2,
        participants: ['one', 'two'], rows, roundQuestions: 20, roundTopics: 4, played: 1,
      },
    }
    if (player) await page.route('http://localhost/**', route => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/v1/rooms/abcd/state') return route.fulfill({ json: snapshot })
      return serveAsset(route, path === '/join/abcd' ? '/index.html' : path)
    })
    else await serveHost(page, snapshot)
    let send
    await page.routeWebSocket('**/live?*', socket => {
      send = () => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: snapshot }))
      send()
    })
    await page.goto('http://localhost/' + (player ? 'join/abcd' : ''))
    const board = page.locator('.price-board')
    const first = board.locator('.game-row button').first()
    await first.waitFor()
    const fill = () => first.evaluate(el => getComputedStyle(el).backgroundColor)
    const active = await fill()
    const colors = () => board.locator('.game-row').evaluateAll(rows => rows.map(row => {
      const title = getComputedStyle(row.querySelector('strong'))
      const cell = getComputedStyle(row.querySelector('button'))
      return { stripe: title.borderLeftColor, ink: cell.color, fill: cell.backgroundColor }
    }))
    const topics = await colors()
    assert.equal(new Set(topics.map(row => row.fill)).size, rows.length)
    assert.ok(topics.every(row => row.stripe === row.ink))
    assert.equal(await page.locator('.game-roster').count(), player ? 0 : 1)
    assert.ok(await first.isEnabled())
    assert.ok(await board.locator('button.spent').isDisabled())
    const label = await board.locator('.game-row strong').first().boundingBox()
    const price = await first.boundingBox()
    assert.ok(player ? price.y >= label.y + label.height : price.x >= label.x + label.width)
    async function capture(name) {
      if (!process.env.SG_CAPTURE) return
      await page.waitForTimeout(600)
      await page.screenshot({ path: '../mockups/board/' + name + '.png' })
    }
    await capture(role)
    if (player) {
      snapshot.revision++
      Object.assign(snapshot.game, { canChoose: false, chooser: 'two' })
      send()
      await board.locator('.game-row button:enabled').first().waitFor({ state: 'detached' })
      await first.evaluate(el => Promise.allSettled(el.getAnimations().map(a => a.finished)))
      assert.notEqual(await fill(), active)
      const waiting = await colors()
      assert.equal(new Set(waiting.map(row => row.fill)).size, 1)
      assert.deepEqual(waiting.map(row => row.stripe), topics.map(row => row.stripe))
      await capture('wait')
    }
    snapshot.revision++
    Object.assign(snapshot.game, {
      phase: 'buzz', phaseId: 'buzz', canChoose: false, remainingMs: 10000,
      question: { prompt: 'Из чего делают гуакамоле?', topic: rows[0].name, points: 100 },
    })
    send()
    await page.locator('.deck-card .deck-text').first().waitFor()
    await page.locator('.deck-flight').waitFor({ state: 'detached' })
    snapshot.revision++
    Object.assign(snapshot.game, { phase: 'review', phaseId: 'review', autoReveal: 'timeout', remainingMs: 1600 })
    send()
    await page.locator('.answer-cue[data-reason="timeout"]').getByText('Время вышло').waitFor()
    await capture(role + '-timeout')
    assert.equal(await page.locator('.deck-card.solution').count(), 0)
    snapshot.revision++
    Object.assign(snapshot.game, { autoReveal: null, publicAnswer: true, remainingMs: null })
    snapshot.game.question.answer = 'Авокадо'
    send()
    await page.locator('.deck-card.solution').getByText('Авокадо').first().waitFor()
    assert.equal(await page.locator('.answer-cue').count(), 0)
  }
})
