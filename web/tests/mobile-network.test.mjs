import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { once } from 'node:events'
import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { createConnection, createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { Transform } from 'node:stream'
import test from 'node:test'
import { fileURLToPath } from 'node:url'
import { chromium, devices } from 'playwright-core'

const root = fileURLToPath(new URL('../../', import.meta.url))
const pack = new URL('./fixtures/mobile-round.zip', import.meta.url)

// One phone gets its own TCP path. Both HTTP and the already-open WebSocket
// pass through it, including browser-generated WebSocket control frames.
async function phoneNetwork(port) {
  const sockets = new Set()
  const network = { delay: 0, stalled: false, downlinkStalled: false }
  function direction(downlink) {
    return new Transform({
      transform(chunk, _, done) {
        if (network.stalled || (downlink && network.downlinkStalled)) return done()
        if (network.delay) setTimeout(() => done(null, chunk), network.delay)
        else done(null, chunk)
      },
    })
  }
  const proxy = createServer(client => {
    const upstream = createConnection({ host: '127.0.0.1', port })
    for (const [socket, peer] of [[client, upstream], [upstream, client]]) {
      sockets.add(socket)
      socket.on('error', () => socket.destroy())
      socket.once('close', () => { sockets.delete(socket); peer.destroy() })
      socket.pipe(direction(socket === upstream)).pipe(peer)
    }
  })
  proxy.listen(0, '127.0.0.1')
  await once(proxy, 'listening')
  return Object.assign(network, {
    origin: 'http://127.0.0.1:' + proxy.address().port,
    close() { for (const socket of sockets) socket.destroy(); proxy.close() },
  })
}

async function waitForHost(server) {
  let output = ''
  for await (const chunk of server.stdout.iterator({ destroyOnReturn: false })) {
    output += chunk
    const url = output.match(/http:\/\/127\.0\.0\.1:\d+\/#host=[a-f0-9]+/)
    if (url) return new URL(url[0])
  }
  throw Error('Сервер завершился до публикации ссылки ведущего')
}

async function startServer(t) {
  const data = await mkdtemp(join(tmpdir(), 'selfgame-mobile-'))
  const cleanup = [() => rm(data, { recursive: true, force: true })]
  t.after(async () => {
    try {
      while (cleanup.length) await cleanup.pop()()
    } finally {
      await Promise.allSettled(cleanup.reverse().map(close => close()))
    }
  })
  const server = spawn('./target/debug/selfgame', {
    cwd: root, env: { ...process.env, SELFGAME_BIND: '127.0.0.1:0', SELFGAME_DATA: data },
    stdio: ['ignore', 'pipe', 'inherit'], signal: t.signal,
  })
  const exited = once(server, 'exit')
  cleanup.push(async () => { server.kill(); await exited })
  const url = await waitForHost(server)
  return { url, cleanup, data }
}

test('Десять мобильных игроков синхронизируются при задержке и обрывах', { timeout: 150_000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const network = await phoneNetwork(Number(url.port))
  cleanup.push(() => network.close())
  const android = await chromium.launch()
  cleanup.push(() => android.close())
  const host = await android.newContext()
  host.setDefaultTimeout(12000)
  const page = await host.newPage()
  await page.goto(url.href)
  await page.getByRole('heading', { name: 'Игровой пак', exact: true }).waitFor()
  const upload = await host.request.post(url.origin + '/api/v1/rooms', { data: await readFile(pack) })
  assert.equal(upload.status(), 201)
  const { roomId } = await upload.json()
  const errors = []
  const phones = await Promise.all(Array.from({ length: 10 }, async (_, i) => {
    const context = await android.newContext(devices[i % 2 ? 'iPhone 13' : 'Pixel 7'])
    context.setDefaultTimeout(12000)
    const phone = await context.newPage()
    phone.on('pageerror', error => errors.push(error.message))
    const name = 'Игрок ' + (i + 1)
    await phone.goto((i === 0 ? network.origin : url.origin) + '/join/' + roomId)
    await phone.getByLabel('Ваше имя').fill(name)
    await phone.getByRole('button', { name: 'Войти в лобби' }).click()
    await phone.locator('.player-lobby-status .ready').waitFor()
    assert.equal(await phone.locator('.player-identity strong').innerText(), name)
    await phone.evaluate(() => {
      const label = document.querySelector('.player-lobby-title small')
      window.seenNames = {}
      new MutationObserver(() => { window.seenNames[label.textContent] ??= Date.now() })
        .observe(label, { childList: true, subtree: true, characterData: true })
    })
    return phone
  }))
  const state = async () => (await host.request.get(url.origin + '/api/v1/rooms/' + roomId + '/state?role=host')).json()
  const roster = (await state()).players
  assert.equal(roster.filter(p => p.connected).length, 10)
  let seq = 0
  async function change() {
    const name = 'Ведущий ' + ++seq
    const start = Date.now()
    const reply = await host.request.post(url.origin + '/api/v1/host/name', { data: { name } })
    assert.equal(reply.status(), 204)
    return { label: 'Ведущий · ' + name, start }
  }
  async function times(group, change) {
    return Promise.all(group.map(async phone => {
      const time = await phone.waitForFunction(label => window.seenNames[label], change.label, { timeout: 5000 })
      return (await time.jsonValue()) - change.start
    }))
  }
  async function measure(label, delay) {
    network.delay = delay
    const latency = [], spread = [], proxyLatency = []
    for (let i = 0; i < 20; i++) {
      const values = await times(phones, await change())
      proxyLatency.push(values[0])
      latency.push(Math.max(...values))
      spread.push(Math.max(...values) - Math.min(...values))
    }
    const p95 = values => values.sort((a, b) => a - b)[Math.ceil(values.length * .95) - 1]
    t.diagnostic(label + ': p95 до последнего DOM ' + p95(latency) + ' мс, разброс ' + p95(spread) + ' мс')
    if (delay) {
      proxyLatency.sort((a, b) => a - b)
      assert.ok(proxyLatency[9] >= delay - 5, 'Задержанный телефон должен получать обновления через прокси')
    }
    assert.ok(p95(latency) < 1000, 'Рассылка регулярно занимает более секунды')
  }
  await measure('Локальная сеть', 0)
  await measure('Один телефон с задержкой 90 мс в каждом направлении', 90)
  network.delay = 0
  // Freeze the renderer while the rest of the room moves ahead twice.
  const sleeping = phones.at(-1)
  const lifecycle = await sleeping.context().newCDPSession(sleeping)
  await lifecycle.send('Page.setWebLifecycleState', { state: 'frozen' })
  try {
    await times(phones.slice(0, -1), await change())
    const current = await change()
    await times(phones.slice(0, -1), current)
    await lifecycle.send('Page.setWebLifecycleState', { state: 'active' })
    await times([sleeping], current)
    assert.equal(await sleeping.locator('.player-lobby-title small').textContent(), current.label)
  } finally {
    await lifecycle.detach()
  }
  const [phone, ...healthy] = phones
  network.stalled = true
  const latest = await change()
  await times(healthy, latest)
  await phone.getByRole('alert').filter({ hasText: /связь с сервером|подключения к сети/i }).waitFor({ timeout: 28_000 })
  assert.equal(await phone.evaluate(label => window.seenNames[label], latest.label), undefined)
  network.stalled = false
  await times([phone], latest)
  await phone.locator('.player-lobby-status .ready').waitFor()
  // Only downstream traffic disappears. The server still receives app pings,
  // so the phone must notice the silent socket using its own watchdog.
  network.downlinkStalled = true
  const stalledAt = Date.now()
  const silent = await change()
  await times(healthy, silent)
  await phone.getByRole('alert').filter({ hasText: /связь с сервером|подключения к сети/i }).waitFor({ timeout: 16_000 })
  t.diagnostic('Телефон обнаружил молчащий входящий канал за ' + (Date.now() - stalledAt) + ' мс')
  network.downlinkStalled = false
  await times([phone], silent)
  const group = phones.slice(0, 4)
  await Promise.all(group.map(p => p.context().setOffline(true)))
  await Promise.all(group.map(p => p.getByRole('alert').filter({ hasText: /связь с сервером|подключения к сети/i }).waitFor({ timeout: 25_000 })))
  const missed = await change()
  await times(phones.slice(4), missed)
  const resumed = Date.now()
  await Promise.all(group.map(p => p.context().setOffline(false)))
  await times(group, missed)
  const resumeTime = Date.now() - resumed
  t.diagnostic('После online последний снимок отображён за ' + resumeTime + ' мс')
  assert.ok(resumeTime < 1500, 'Событие online должно обходить таймер обычного повтора')
  assert.deepEqual((await state()).players.map(p => p.id), roster.map(p => p.id))
  await page.getByRole('button', { name: 'Начать игру' }).click()
  await Promise.all(phones.map(p => p.getByText('Ведущий проверяет пак', { exact: true }).waitFor()))
  await page.getByRole('button', { name: 'Подтвердить и начать' }).click()
  await Promise.all(phones.map(p => p.locator('.player-lobby-card').waitFor({ state: 'detached' })))
  assert.equal((await state()).game.participants.length, 10)
  await page.getByRole('heading', { name: 'Раунд 1', exact: true }).click()
  await page.getByRole('heading', { name: 'Темы раунда', exact: true }).waitFor()
  await page.keyboard.press('ArrowRight')
  await page.locator('.game-row button:enabled').first().click()
  await page.getByRole('button', { name: 'Открыть приём сигналов' }).click()
  await Promise.all(phones.map(p => p.locator('.player-signal-button:enabled').waitFor()))
  const dockAtBottom = await phone.locator('.player-question-dock').evaluate(dock =>
    Math.abs(dock.getBoundingClientRect().bottom - window.innerHeight) <= 1)
  assert.ok(dockAtBottom, 'Панель ответа должна находиться у нижнего края экрана')
  network.delay = 90
  // All browser contexts share this machine's wall clock. Schedule clicks
  // ahead so the order of Playwright calls does not select the winner.
  const at = Date.now() + 300
  const presses = await Promise.all(phones.map(p => p.evaluate(at => new Promise(resolve => {
    setTimeout(() => {
      const button = document.querySelector('.player-signal-button')
      const active = !!button && !button.disabled
      if (active) button.click()
      resolve(active)
    }, Math.max(0, at - Date.now()))
  }), at)))
  assert.ok(presses.filter(Boolean).length >= 2, 'Несколько игроков должны успеть подать сигнал')
  await Promise.all(phones.map(p => p.waitForFunction(() =>
    document.querySelector('.player-signal-summary p')?.textContent.match(/^(Вы отвечаете|Отвечает )/))))
  const { game } = await state()
  assert.equal(game.phase, 'answer')
  const speaker = roster.find(p => p.id === game.speaker)?.name
  assert.ok(speaker)
  for (const p of phones) {
    const mine = await p.locator('.player-score strong').first().textContent()
    const hint = await p.locator('.player-signal-summary p').textContent()
    assert.ok(mine === speaker ? hint.startsWith('Вы отвечаете') : hint === 'Отвечает ' + speaker)
  }
  assert.deepEqual(errors, [])
})

for (const early of [true, false]) {
  test('Возврат всех в лобби ' + (early ? 'после досрочного завершения' : 'после финала'), { timeout: 120_000 }, async t => {
    const { url, cleanup } = await startServer(t)
    const browser = await chromium.launch()
    cleanup.push(() => browser.close())
    const host = await browser.newPage()
    host.setDefaultTimeout(12_000)
    await host.goto(url.href)
    const button = (page, name) => page.getByRole('button', { name })
    await host.getByRole('heading', { name: 'Игровой пак' }).waitFor()
    const upload = await host.request.post(url.origin + '/api/v1/rooms', { data: await readFile(pack) })
    assert.equal(upload.status(), 201)
    const { roomId } = await upload.json()
    const displayTicket = await host.request.post(url.origin + '/api/v1/rooms/' + roomId + '/display', { data: {} })
    const display = await browser.newPage()
    await display.goto(new URL((await displayTicket.json()).path, url.origin).href)
    const phones = await Promise.all(['Алиса', 'Борис'].map(async name => {
      const phone = await browser.newPage(devices['Pixel 7'])
      phone.setDefaultTimeout(10_000)
      await phone.goto(url.origin + '/join/' + roomId)
      await phone.getByLabel('Ваше имя').fill(name)
      await button(phone, 'Войти в лобби').click()
      await phone.getByText('Ожидаем старта игры').waitFor()
      return phone
    }))
    const state = async () => (await host.request.get(url.origin + '/api/v1/rooms/' + roomId + '/state?role=host')).json()
    // This fixture listens only on loopback, so it needs a manual display origin.
    await button(host, 'Адрес подключения').click()
    await host.getByLabel('Адрес компьютера в локальной сети').fill(url.origin)
    const seats = (await state()).players.map(p => p.id)
    assert.equal(seats.length, 2)
    const start = button(host, 'Начать игру →')
    await start.click()
    await button(host, 'Подтвердить и начать').click()
    await button(host, 'К темам').click()
    await button(host, 'Открыть поле').click()
    await host.locator('.game-row button:enabled').first().waitFor()
    await button(host.locator('.round-toolbar'), 'Общий экран').click()
    const displayDialog = host.getByRole('dialog', { name: 'Общий экран' })
    await displayDialog.waitFor()
    const displayLink = new URL(await displayDialog.getByLabel('Ссылка для отдельного экрана').inputValue())
    assert.equal(displayLink.pathname, '/display/' + roomId)
    assert.match(displayLink.hash, /^#display=.+/)
    await displayDialog.getByText('Закрыть', { exact: true }).click()
    const absent = phones[1]
    if (early) {
      await absent.context().setOffline(true)
      await button(host, 'Завершить игру').click()
      await button(host.getByRole('dialog'), 'Завершить игру').click()
    } else {
      const playedPrompts = new Set()
      for (let i = 0; i < 20; i++) {
        await host.locator('.game-row button:enabled').first().click()
        await button(host, 'Пропустить вопрос').click()
        await button(host.getByRole('dialog'), 'Пропустить вопрос').click()
        if (i === 0) {
          await Promise.all([host, display, ...phones].map(page =>
            page.locator('.answer-cue[data-reason="skip"]').waitFor()))
          await Promise.all([host, display, ...phones].map(page =>
            page.locator('.deck-card.solution').waitFor()))
        } else {
          // The host can reveal immediately instead of waiting for the automatic reveal.
          await host.getByRole('button', {name:'Показать ответ', exact:true}).click()
        }
        await host.getByText('Ответ отображён', {exact:true}).waitFor()
        playedPrompts.add((await state()).game.question.prompt)
        await button(host, 'К полю').click()
      }
      await button(host, 'Промежуточный итог').click()
      await button(host, 'К финалу').click()
      for (let i = 0; i < 2; i++) {
        const view = await state()
        const name = view.players.find(p => p.id === view.game.finalRound.turn).name
        const phone = phones[name === 'Алиса' ? 0 : 1]
        await phone.locator('.final-stage-card .topicCards button:enabled').first().click()
        await host.getByText('Исключены', { exact: true }).waitFor({ state: i === 0 ? 'visible' : 'hidden' })
      }
      for (const phone of phones) {
        await phone.getByLabel('Ваша ставка').fill('0')
        await button(phone, 'Подтвердить ставку').click()
      }
      await phones[0].getByLabel('Ваш ответ').waitFor()
      const finalPrompt = (await state()).game.finalRound.prompt
      assert.ok(finalPrompt)
      assert.ok(!playedPrompts.has(finalPrompt))
      for (const phone of phones) {
        await phone.getByLabel('Ваш ответ').fill('Ответ')
        await button(phone, 'Отправить').click()
      }
      const firstAnswer = button(host, 'Показать первый ответ')
      await firstAnswer.waitFor()
      const playerCard = host.locator('.final-result-player')
      assert.equal(await playerCard.count(), 0)
      await firstAnswer.click()
      await playerCard.waitFor()
      for (const page of [host, display]) {
        await page.locator('.speaker-toast').getByText('Разбор ответа', { exact: true }).waitFor()
      }
      assert.equal(await playerCard.locator('.final-player-answer strong').innerText(), 'Ответ')
      assert.equal(await host.locator('.host-answer .answer-private small').innerText(), 'Ответ из пака')
      assert.equal(await playerCard.locator('button').count(), 2)
      await playerCard.locator('button.accept-answer').click()
      await playerCard.getByText('Верно', { exact: true }).waitFor()
      for (const page of [host, display]) {
        await page.locator('.speaker-toast').getByText('Верно', { exact: true }).waitFor()
      }
      const nextAnswer = button(host, 'Показать следующий ответ')
      const questionBox = await host.locator('.final-review-card').boundingBox()
      const playerBox = await playerCard.boundingBox()
      assert.ok(playerBox.height > questionBox.height)
      assert.ok((await nextAnswer.boundingBox()).y > questionBox.y + questionBox.height)
      await nextAnswer.click()
      await playerCard.locator('button.reject-answer').click()
      await playerCard.getByText('Неверно', { exact: true }).waitFor()
      for (const page of [host, display]) {
        await page.locator('.speaker-toast').getByText('Неверно', { exact: true }).waitFor()
      }
      await absent.context().setOffline(true)
      await button(host, 'Подвести итоги').click()
    }
    for (const page of [host, display, phones[0]]) {
      await page.locator('.results').getByText('Алиса', { exact: true }).waitFor({ timeout: 6000 })
      await page.locator('.results').getByText('Борис', { exact: true }).waitFor()
    }
    await button(host, 'В лобби').click()
    await start.waitFor()
    await display.locator('.lobby-shell').waitFor({ timeout: 6000 })
    await phones[0].getByText('Ожидаем старта игры').waitFor()
    await absent.context().setOffline(false)
    await absent.getByText('Ожидаем старта игры').waitFor()
    const lobby = await state()
    assert.equal(lobby.game.phase, 'lobby')
    assert.deepEqual(lobby.players.map(p => p.id), seats)
    assert.ok(lobby.players.every(p => p.connected))
    // Only the host starts another game, reusing this room and the same seats.
    await start.click()
    await button(host, 'Подтвердить и начать').click()
    for (const page of [...phones, display]) await page.getByRole('heading', { name: 'Раунд 1', exact: true }).waitFor()
  })
}

test('Закрытие лобби освобождает комнату и позволяет запустить новый пак без игроков', { timeout: 40_000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const host = await browser.newPage()
  host.setDefaultTimeout(7000)
  const choosePack = host.getByRole('heading', { name: 'Игровой пак', exact: true })
  await host.goto(url.href)
  await choosePack.waitFor()
  const body = await readFile(pack)
  const upload = () => host.request.post(url.origin + '/api/v1/rooms', { data: body })
  const first = await upload()
  assert.equal(first.status(), 201)
  const { roomId } = await first.json()
  const phone = await browser.newPage(devices['Pixel 7'])
  await phone.goto(url.origin + '/join/' + roomId)
  await phone.getByLabel('Ваше имя').fill('Игрок')
  await phone.getByRole('button', { name: 'Войти в лобби' }).click()
  await phone.getByText('Ожидаем старта игры').waitFor()
  await host.getByRole('button', { name: 'Закрыть лобби' }).click()
  await host.getByRole('dialog').getByRole('button', { name: 'Закрыть лобби' }).click()
  await choosePack.waitFor()
  assert.equal((await phone.request.get(url.origin + '/api/v1/rooms/' + roomId + '/invitation')).status(), 404)
  const next = await upload()
  assert.equal(next.status(), 201)
  const fresh = await next.json()
  assert.notEqual(fresh.roomId, roomId)
  assert.deepEqual(fresh.players, [])
  await host.getByRole('button', { name: 'Начать игру →' }).click()
  await host.getByRole('button', { name: 'Подтвердить и начать' }).click()
  await host.getByRole('heading', { name: 'Раунд 1', exact: true }).waitFor()
})

test('Конструктор сохраняет названия вместе и отбрасывает локальные правки при выборе версии сервера', { timeout: 20000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const host = await browser.newPage()
  host.setDefaultTimeout(5000)
  await host.addInitScript(() => localStorage.setItem('selfgame:recent-drafts', 'null'))
  await host.goto(url.href)
  const button = name => host.getByRole('button', { name })
  await button('Конструктор').click()
  await host.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await host.locator('.wizard-steps button').nth(2).click()
  const first = host.locator('#topic-field-0')
  await first.waitFor()
  const edits = []
  await host.route('**/api/v1/drafts/*', route => {
    if (route.request().method() !== 'PATCH') return route.continue()
    edits.push(route.request().postDataJSON())
    if (edits.length === 2) return route.fulfill({ status: 409, json: { error: { code: 'REVISION_CONFLICT' } } })
    return route.continue()
  })
  const saved = host.waitForResponse(response => response.request().method() === 'PATCH')
  await first.fill('Первая тема')
  await host.locator('#topic-field-1').fill('Вторая тема')
  assert.equal((await saved).status(), 200)
  assert.equal(edits[0].payload.topics.length, 2)
  await first.fill('Правка в другой вкладке')
  await button('Сравнить версии').click()
  await button('Открыть версию сервера').click()
  assert.equal(await first.inputValue(), 'Первая тема')
  await host.locator('.wizard-steps button').nth(3).click()
  await host.locator('.selection-grid').waitFor()
  assert.equal(edits.length, 2)
})

test('Фоновая запись ZIP сохраняет выбранную версию и не блокирует правки', { timeout: 30000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ viewport: { width: 1040, height: 770 } })
  page.setDefaultTimeout(5000)
  // Keep the system file dialog out of automation. Use real server bytes and a slow sink.
  await page.addInitScript(() => {
    window.showSaveFilePicker = async () => ({
      createWritable: async () => new WritableStream({
        start() { window.parts = [] },
        write(chunk) { window.parts.push(chunk) },
        close() { return new Promise(resolve => { window.finishFile = resolve }) },
      }),
    })
  })
  await page.goto(url.href)
  const button = name => page.getByRole('button', { name, exact: true })
  await button('Конструктор').click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  const steps = page.locator('.wizard-steps button')
  await steps.first().click()
  const title = page.getByPlaceholder('Вечер викторин')
  await title.fill('Исходный пак')
  await page.locator('.archive-button').click()
  await button('Сохранить').click()
  await page.waitForFunction(() => !!window.finishFile)
  const dialog = page.locator('.archive-modal[open]')
  assert.equal(await dialog.locator('.archive-stub').innerText(), '99%')
  await button('Скрыть').click()
  await page.locator('.archive-circle.visible').waitFor()
  await page.getByText('Сохраняем архив в фоне').waitFor()
  await title.fill('Новая версия')
  await steps.nth(2).click()
  await page.locator('#topic-field-0').waitFor()
  await page.locator('.archive-circle').click()
  await dialog.locator('button:enabled').first().waitFor()
  await button('Скрыть').click()
  await page.locator('.archive-circle.visible').waitFor()
  await page.evaluate(() => window.finishFile())
  await page.locator('.archive-toast').getByText('Архив сохранён').waitFor()
  await page.locator('.archive-circle.visible').click()
  await dialog.getByText('Архив сохранён').waitFor()
  await button('Готово').click()
  await steps.first().click()
  assert.equal(await title.inputValue(), 'Новая версия')
  const original = await page.evaluate(async () => {
    const response = await fetch('/api/v1/drafts/import', { method: 'POST', body: new Blob(window.parts) })
    return (await response.json()).draft.title
  })
  assert.equal(original, 'Исходный пак')

  // A background completion pops even when the foreground effect would be the relay.
  await page.evaluate(() => {
    window.finishFile = undefined
    Math.random = () => 0.1
  })
  await page.locator('.archive-button').click()
  await button('Сохранить').click()
  await page.waitForFunction(() => !!window.finishFile)
  await button('Скрыть').click()
  await page.locator('[data-motion="relay"] .archive-circle.visible').waitFor()
  await page.evaluate(() => window.finishFile())
  await page.locator('.archive-toast').getByText('Архив сохранён').waitFor()
  await page.locator('.burst-dot').first().waitFor()
  await page.locator('.archive-layer').waitFor({ state: 'detached' })
  assert.equal(await title.inputValue(), 'Новая версия')
})

test('Фоновый импорт сохраняет открытый редактор, обычное скачивание передаёт ZIP браузеру', { timeout: 25000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  page.setDefaultTimeout(5000)
  await page.addInitScript(() => {
    window.showSaveFilePicker = undefined
    Reflect.deleteProperty(AbortSignal.prototype, 'throwIfAborted')
    Reflect.deleteProperty(AbortSignal.prototype, 'reason')
  })
  await page.goto(url.href)
  const button = name => page.getByRole('button', { name })
  await button('Конструктор').click()
  const gate = Promise.withResolvers()
  await page.route('**/drafts/import', async route => {
    const response = await route.fetch({ data: await readFile(pack) })
    assert.equal(response.status(), 201)
    await gate.promise
    await route.fulfill({ response })
  })
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await button('Скрыть').click()
  await button('Создать пак').click()
  const name = page.getByPlaceholder('Вечер викторин')
  await name.fill('Другой пак')
  gate.resolve()
  await page.locator('.archive-toast').getByText('Пак добавлен в библиотеку').waitFor()
  assert.equal(await name.inputValue(), 'Другой пак')
  await page.locator('.archive-button').click()
  const cover = page.getByRole('dialog', { name: 'Скачать архив' })
  const filename = cover.getByLabel('Имя файла')
  assert.equal(await filename.inputValue(), 'Другой пак')
  assert.equal(await cover.locator('.filename-row').evaluate(el => el.clientWidth), 482)
  await filename.fill('Другой пак.zip')
  const downloaded = page.waitForEvent('download')
  await button('Скачать ZIP').click()
  const file = await downloaded
  assert.equal(await file.failure(), null)
  assert.equal(file.suggestedFilename(), 'Другой пак.zip')
  assert.equal(await page.locator('.archive-modal form').count(), 0)
  await page.getByText('Скачивание передано браузеру').waitFor()
  await button('Готово').click()
  await button('К списку паков').click()
  await page.locator('.draft-library li').nth(1).waitFor()
})

test('При ошибке экспорта можно повторить, свернуть и отменить без повторного запроса', { timeout: 20000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ viewport: { width: 375, height: 812 } })
  page.setDefaultTimeout(5000)
  await page.addInitScript(() => { window.showSaveFilePicker = undefined })
  await page.goto(url.href)
  const button = name => page.getByRole('button', { name })
  await button('Конструктор').click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  let count = 0
  const gate = Promise.withResolvers()
  await page.route('**/exports', async route => {
    count++
    if (count === 1) return route.fulfill({ status: 503 })
    await gate.promise
    return route.abort()
  })
  await page.locator('.archive-button').click()
  const cover = page.locator('.archive-cover')
  assert.equal(await cover.evaluate(el => el.scrollWidth - el.clientWidth), 0)
  await button('Скачать ZIP').click()
  const panel = page.locator('.archive-panel')
  await panel.getByText('Не удалось сохранить архив', { exact: true }).waitFor()
  await panel.getByRole('button', { name: 'Повторить' }).click()
  await panel.getByText('Собираем ZIP с вложениями').waitFor()
  assert.equal(await panel.evaluate(el => el.scrollWidth - el.clientWidth), 0)
  await button('Скрыть').click()
  const circle = page.locator('.archive-circle.visible')
  await circle.waitFor()
  const toast = await page.locator('.archive-toast').boundingBox()
  assert.ok(toast.x + toast.width < (await circle.boundingBox()).x)
  await page.locator('.archive-button').click()
  await button('Отменить').click()
  await button('Да, отменить').click()
  await page.locator('.archive-toast').getByText('Сохранение отменено').waitFor()
  gate.resolve()
  await page.locator('.wizard-steps button').first().click()
  assert.equal(count, 2)
})

test('Зависшая передача ZIP прерывается по бездействию и допускает повтор', { timeout: 20000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  page.setDefaultTimeout(4000)
  await page.addInitScript(() => {
    // Shorten the idle deadline only, leaving the absolute archive limit unchanged.
    const schedule = window.setTimeout.bind(window)
    window.setTimeout = (fn, delay, ...args) => schedule(fn, delay === 35000 ? 250 : delay, ...args)
    const send = window.fetch
    let downloads = 0
    window.fetch = (...args) => {
      if (String(args[0]).includes('/exports/') && ++downloads === 1) {
        return Promise.resolve(new Response(new ReadableStream({
          start(controller) { controller.enqueue(new Uint8Array([80, 75])) },
          cancel() { window.readerStopped = true },
        }), { headers: { 'content-length': '512' } }))
      }
      return send(...args)
    }
    window.showSaveFilePicker = async () => ({
      createWritable: async () => new WritableStream({
        abort() { window.writerStopped = true },
        close() { window.writerClosed = true },
      }),
    })
  })
  await page.goto(url.href)
  const button = name => page.getByRole('button', { name, exact: true })
  await button('Конструктор').click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.archive-button').click()
  await button('Сохранить').click()
  await page.locator('.archive-panel [role=alert]').waitFor()
  await page.waitForFunction(() => window.readerStopped && window.writerStopped)
  assert.equal(await page.evaluate(() => !!window.writerClosed), false)
  await button('Повторить').click()
  await page.getByText('Архив сохранён', { exact: true }).waitFor()
  assert.equal(await page.evaluate(() => window.writerClosed), true)
})

test('Зависшая отправка ZIP останавливается, повтор открывает пак один раз', { timeout: 15000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(4000)
  await page.addInitScript(() => {
    const schedule = window.setTimeout.bind(window)
    window.setTimeout = (fn, delay, ...args) => schedule(fn, delay === 35000 ? 300 : delay, ...args)
    const send = XMLHttpRequest.prototype.send
    window.uploadAttempts = 0
    XMLHttpRequest.prototype.send = function (body) {
      if (body instanceof File && ++window.uploadAttempts === 1) {
        // The network stops after the first chunk. No load/error event arrives.
        this.upload.dispatchEvent(new ProgressEvent('progress', { loaded: 10 }))
        this.abort = () => {
          window.uploadAborted = true
          this.dispatchEvent(new Event('abort'))
          this.dispatchEvent(new Event('loadend'))
        }
        return
      }
      return send.call(this, body)
    }
  })
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.archive-panel [role=alert]').waitFor()
  assert.equal(await page.evaluate(() => window.uploadAborted), true)
  await page.getByRole('button', { name: 'Повторить', exact: true }).click()
  await page.locator('.wizard-steps').waitFor()
  assert.equal(await page.evaluate(() => window.uploadAttempts), 2)
  assert.equal(await page.locator('.archive-modal').count(), 0)
})

test('Конструктор восстанавливает импорт по ID после потери событий отправки и ответа', { timeout: 15000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  page.setDefaultTimeout(5000)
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
  const created = Promise.withResolvers()
  await page.route('**/api/v1/drafts/import', async route => {
    const response = await route.fetch({ data: await readFile(pack) })
    assert.equal(response.status(), 201)
    const { draftId } = await response.json()
    created.resolve({ draftId, id: route.request().headers()['x-selfgame-operation'] })
    // The upstream request succeeded. The page never receives its response.
    await route.abort('failed')
  })
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор', exact: true }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  const { id, draftId } = await created.promise
  await page.locator('.wizard-steps').waitFor()
  assert.equal(await page.locator('.archive-panel [role=alert]').count(), 0)
  const status = await page.request.get(url.origin + '/api/v1/drafts/import/' + id)
  assert.equal((await status.json()).draft.draftId, draftId)
  const retry = await page.request.post(url.origin + '/api/v1/drafts/import', {
    headers: { 'X-SelfGame-Operation': id }, data: await readFile(pack),
  })
  assert.equal(retry.status(), 201)
  assert.equal((await retry.json()).draftId, draftId)
})

async function mediaEditor(t, quiz = false, nativeDownload = false, slowWriter = false) {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage(quiz ? { hasTouch: true, viewport: { width: 390, height: 844 } } : {})
  page.setDefaultTimeout(4000)
  if (slowWriter) await page.addInitScript(() => {
    window.pendingWrite = -1
    const hold = () => new Promise(resolve => {
      window.pendingWrite++
      window.acknowledge = resolve
    })
    window.showSaveFilePicker = async () => ({
      createWritable: async () => new WritableStream({ write: hold, close: hold }),
    })
  })
  if (nativeDownload) await page.addInitScript(() => { window.showSaveFilePicker = undefined })
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  if (quiz) {
    await page.locator('.wizard-steps button').nth(2).click()
    await page.locator('.topic-gear').first().click()
    const rules = page.locator('.topic-rules-dialog')
    await rules.getByText('Викторина', { exact: true }).click()
    const count = await rules.getByRole('spinbutton', { name: 'Вариантов на вопрос' }).boundingBox()
    const toggle = await rules.getByRole('checkbox', { name: /Викторина/ }).boundingBox()
    assert.ok(count.x + count.width <= toggle.x)
    assert.ok(Math.abs(count.y + count.height / 2 - toggle.y - toggle.height / 2) < 1)
    await rules.locator('.primary').click()
  }
  await page.locator('.wizard-steps button').nth(3).click()
  await page.locator('.round-selection button').first().click()
  await page.locator('.selection-grid:not(.round-selection) button').first().click()
  const editor = page.locator('.question-editor')
  const prompt = editor.locator('.builder-panel').first()
  const answer = editor.locator('.builder-panel').last()
  await editor.locator('.field-actions').first().waitFor()
  for (const side of [prompt, answer]) {
    assert.deepEqual(await side.locator('.field-actions .attach-media').allTextContents(),
      ['+ Прикрепить медиа', '+ Добавить пояснение'])
  }
  const uploads = []
  const swaps = []
  const errors = []
  page.on('pageerror', error => errors.push(error.message))
  page.on('request', req => {
    if (req.method() === 'PATCH' && req.postDataJSON().type === 'swapMedia') swaps.push(req.postDataJSON().operationId)
    if (req.method() === 'POST' && req.url().endsWith('/assets')) uploads.push(req.url())
  })
  async function attach(side, color) {
    await side.locator('[data-media-side] .attach-media').click()
    const dialog = page.locator('.builder-media-dialog')
    const png = await page.evaluate(fill => {
      const canvas = document.createElement('canvas')
      const ctx = canvas.getContext('2d')
      ctx.fillStyle = fill
      ctx.fillRect(0, 0, canvas.width, canvas.height)
      return canvas.toDataURL().split(',')[1]
    }, color)
    await dialog.locator('input[type=file]').setInputFiles({
      name: 'test.png', mimeType: 'image/png', buffer: Buffer.from(png, 'base64'),
    })
    await dialog.getByRole('button', { name: 'Сохранить' }).click()
    await dialog.waitFor({ state: 'hidden' })
    return side.locator('.attachment-thumb img').getAttribute('src')
  }
  return { page, editor, prompt, answer, uploads, swaps, errors, attach }
}

test('Форматирование фрагментов отмечается в поле, снимается и сохраняется в превью и ZIP', async t => {
  const { page, editor, errors } = await mediaEditor(t, false, true)
  await page.getByRole('button', { name: 'Добавить пояснение к вопросу' }).click()
  await page.getByRole('button', { name: 'Добавить пояснение к ответу' }).click()
  const cases = [
    ['prompt', 'Вопрос', '  Какой 🌊 океан?', '🌊 океан', 'Жирный', 'bold'],
    ['answer', 'Ответ', 'Тихий океан', 'Тихий', 'Курсив', 'italic'],
    ['promptExplanation', 'Пояснение к вопросу', 'Вставка\n' + 'Строка пояснения\n'.repeat(8) + '<br>', '<br>', 'Код', 'code'],
    ['explanation', 'Пояснение к ответу', 'Карта мира', 'Карта', 'Зачёркнутый', 'strike'],
  ]
  async function select(field, part) {
    await field.evaluate((input, content) => {
      input.focus()
      const start = input.value.indexOf(content)
      input.setSelectionRange(start, start + content.length)
      input.dispatchEvent(new Event('select'))
    }, part)
  }
  for (const [_, label, value, part, command] of cases) {
    const field = editor.getByRole('textbox', { name: label, exact: true })
    await field.fill(value)
    await select(field, part)
    const toolbar = editor.getByRole('group', { name: 'Форматирование поля «' + label + '»' })
    await toolbar.getByRole('button', { name: command, exact: true }).click()
    const highlights = field.locator('..').locator('.format-highlights')
    assert.equal(await highlights.textContent(), value)
    assert.deepEqual(await highlights.locator('mark').allTextContents(), [part])
    if (label === 'Вопрос') {
      await toolbar.getByRole('button', { name: 'Подчёркнутый' }).click()
      assert.equal(await toolbar.getByRole('button', { name: 'Жирный' }).getAttribute('aria-pressed'), 'true')
      assert.equal(await toolbar.getByRole('button', { name: 'Подчёркнутый' }).getAttribute('aria-pressed'), 'true')
      await toolbar.getByRole('button', { name: 'Обычный текст' }).click()
      assert.equal(await highlights.count(), 0)
      await toolbar.getByRole('button', { name: command, exact: true }).click()
      await field.evaluate(input => {
        input.setSelectionRange(0, 0)
        input.dispatchEvent(new Event('select'))
      })
      await field.press('Home')
      await field.press('Space')
      assert.deepEqual(await highlights.locator('mark').allTextContents(), [part])
    }
    if (label === 'Пояснение к вопросу') {
      await field.evaluate(input => { input.scrollTop = input.scrollHeight })
      await page.waitForFunction(id => {
        const input = document.getElementById(id)
        const layer = input.parentElement.querySelector('.format-highlights')
        return input.scrollTop > 0 && input.scrollTop === layer.scrollTop &&
          input.clientWidth === layer.clientWidth && input.clientHeight === layer.clientHeight
      }, await field.getAttribute('id'))
      await select(field, 'Вставка')
      await toolbar.getByRole('button', { name: 'Курсив' }).click()
      assert.deepEqual(await highlights.locator('mark').allTextContents(), ['Вставка', part])
      await field.press('End')
      const clear = toolbar.getByRole('button', { name: 'Убрать все стили' })
      await clear.click()
      assert.equal(await highlights.count(), 0)
      assert.equal(await field.inputValue(), value)
      assert.equal(await clear.isDisabled(), true)
      await select(field, part)
      await toolbar.getByRole('button', { name: command, exact: true }).click()
    }
  }
  await page.getByText('✓ Сохранено').waitFor()
  await page.setViewportSize({ width: 320, height: 780 })
  assert.equal(await editor.locator('.format-heading').evaluateAll(rows => rows.every(row =>
    row.scrollWidth <= row.clientWidth && row.querySelector('label').getBoundingClientRect().right <=
      row.querySelector('.format-tools').getBoundingClientRect().left)), true)
  await page.getByRole('button', { name: 'Превью', exact: true }).click()
  const dialog = page.locator('.builder-preview-dialog')
  assert.equal(await dialog.locator('.question-stage strong').innerText(), '🌊 океан')
  assert.equal(await dialog.locator('.question-stage code').innerText(), '<br>')
  assert.equal(await dialog.locator('.host-answer em').innerText(), 'Тихий')
  assert.equal(await dialog.locator('.host-answer s').innerText(), 'Карта')
  await dialog.getByRole('button', { name: 'Игрок', exact: true }).click()
  assert.equal(await dialog.locator('.deck-card h3 strong').innerText(), '🌊 океан')
  const code = dialog.locator('.deck-card code')
  assert.equal(await code.innerText(), '<br>')
  assert.ok(await code.evaluate(el => {
    const style = getComputedStyle(el)
    return style.backgroundColor !== 'rgba(0, 0, 0, 0)' && parseFloat(style.borderRadius) > 0 &&
      parseFloat(style.paddingInlineStart) > 0 && style.fontFamily.includes('monospace')
  }))
  await page.keyboard.press('Escape')
  await dialog.waitFor({ state: 'hidden' })
  await page.locator('.archive-button').click()
  const downloaded = page.waitForEvent('download')
  await page.getByRole('button', { name: 'Скачать ZIP' }).click()
  const data = await readFile(await (await downloaded).path())
  const imported = await page.request.post(new URL('/api/v1/drafts/import', page.url()).href, { data })
  assert.equal(imported.status(), 201)
  const { draft } = await imported.json()
  const card = draft.topics.flatMap(topic => topic.questions).find(q => q.answer === 'Тихий океан')
  for (const [key, _, value, part, , style] of cases) {
    const plain = value.trim()
    const start = plain.indexOf(part)
    assert.equal(card[key], plain)
    assert.deepEqual(card.textStyles[key], [{ start, end: start + part.length, styles: [style] }])
  }
  assert.deepEqual(errors, [])
})

test('Курсор показывает стиль под ним и снимает его только с текущего слова', async t => {
  const { page, editor, errors } = await mediaEditor(t)
  const field = editor.getByRole('textbox', { name: 'Вопрос', exact: true })
  const toolbar = editor.getByRole('group', { name: 'Форматирование поля «Вопрос»' })
  const italic = toolbar.getByRole('button', { name: 'Курсив' })
  const bold = toolbar.getByRole('button', { name: 'Жирный' })
  const highlights = field.locator('..').locator('.format-highlights mark')
  await field.fill('я пошел гулять')
  await field.evaluate(input => input.setSelectionRange(0, 0))
  for (let i = 0; i < 7; i++) await field.press('Shift+ArrowRight')
  await italic.click()
  await field.press('ArrowLeft')
  await field.press('ArrowRight')
  assert.equal(await italic.getAttribute('aria-pressed'), 'true')
  await italic.click()
  assert.deepEqual(await highlights.allTextContents(), [' пошел'])
  assert.equal(await field.evaluate(input => input.selectionStart === 1 && input.selectionEnd === 1), true)
  assert.equal(await italic.isDisabled(), true)

  await field.press('ArrowRight')
  for (let i = 0; i < 5; i++) await field.press('Shift+ArrowRight')
  await bold.click()
  await field.press('ArrowLeft')
  await field.press('ArrowRight')
  assert.equal(await field.evaluate(input => input.selectionStart === 3 && input.selectionEnd === 3), true)
  assert.equal(await italic.getAttribute('aria-pressed'), 'true')
  assert.equal(await bold.getAttribute('aria-pressed'), 'true')
  await italic.click()
  assert.equal(await italic.getAttribute('aria-pressed'), 'false')
  assert.equal(await bold.getAttribute('aria-pressed'), 'true')
  assert.equal(await field.inputValue(), 'я пошел гулять')
  for (let i = 0; i < 6; i++) await field.press('ArrowRight')
  assert.equal(await bold.isDisabled(), true)
  await page.getByRole('button', { name: 'Превью', exact: true }).click()
  const heading = page.locator('.builder-preview-dialog .question-stage h3')
  assert.equal(await heading.locator('strong').innerText(), 'пошел')
  assert.equal(await heading.locator('em').textContent(), ' ')
  assert.deepEqual(errors, [])
})

test('AVIF на обеих сторонах карточки остаётся фото после экспорта и импорта', async t => {
  const { page, prompt, answer, uploads } = await mediaEditor(t, false, true)
  const photo = await readFile(new URL('./fixtures/photo.avif', import.meta.url))
  const dialog = page.locator('.builder-media-dialog')
  for (const side of [prompt, answer]) {
    await side.locator('[data-media-side] .attach-media').click()
    const chosen = page.waitForEvent('filechooser')
    await dialog.getByRole('button', { name: /Фото/ }).click()
    const picker = await chosen
    assert.match(await picker.element().getAttribute('accept'), /image\/avif/)
    await picker.setFiles({ name: 'Тест.AVIF', mimeType: side === prompt ? '' : 'image/avif', buffer: photo })
    await dialog.getByText('image/avif').waitFor()
    await dialog.getByRole('button', { name: 'Сохранить' }).click()
    await dialog.waitFor({ state: 'hidden' })
    assert.equal(await side.locator('.attachment-meta small').innerText(), 'Изображение · AVIF')
    const thumb = side.locator('.attachment-thumb img')
    assert.equal(await thumb.evaluate(async img => { await img.decode(); return img.naturalWidth }), 64)
    const response = await page.request.get(new URL(await thumb.getAttribute('src'), page.url()).href)
    assert.equal(response.headers()['content-type'], 'image/avif')
    assert.deepEqual(await response.body(), photo)
  }
  assert.ok(uploads.length)
  await page.locator('.archive-button').click()
  const downloaded = page.waitForEvent('download')
  await page.getByRole('button', { name: 'Скачать ZIP' }).click()
  const data = await readFile(await (await downloaded).path())
  const imported = await page.request.post(new URL('/api/v1/drafts/import', page.url()).href, { data })
  assert.equal(imported.status(), 201)
  const { draft } = await imported.json()
  const card = draft.topics.flatMap(topic => topic.questions).find(q => q.promptMime === 'image/avif')
  assert.equal(card.answerMime, 'image/avif')
  assert.equal(card.promptPhoto, card.answerPhoto)
})

test('Старый сервер не может заменить AVIF видеозаписью при сохранении', async t => {
  const { page, prompt } = await mediaEditor(t)
  await page.route('**/drafts/*/assets', async route => {
    const response = await route.fetch()
    await route.fulfill({ response, json: { ...await response.json(), mime: 'video/mp4' } })
  }, { times: 1 })
  await prompt.locator('[data-media-side] .attach-media').click()
  const dialog = page.locator('.builder-media-dialog')
  await dialog.locator('input[type=file]').setInputFiles({
    name: 'фото.avif', mimeType: 'application/octet-stream',
    buffer: await readFile(new URL('./fixtures/photo.avif', import.meta.url)),
  })
  await dialog.getByText('image/avif').waitFor()
  const save = dialog.getByRole('button', { name: 'Сохранить' })
  await save.click()
  await dialog.getByText(/Сервер распознал AVIF как видео/).waitFor()
  assert.equal(await prompt.locator('.attachment-tile').count(), 0)
  await save.click()
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await prompt.locator('.attachment-meta small').innerText(), 'Изображение · AVIF')
})

test('Превью игрока показывает видео и GIF целиком на обеих сторонах вопроса', { timeout: 30000 }, async t => {
  const { page, prompt, answer, errors } = await mediaEditor(t)
  for (const [side, file] of [[prompt, 'wide.gif'], [answer, 'portrait.webm']]) {
    await side.locator('[data-media-side] .attach-media').click()
    const dialog = page.locator('.builder-media-dialog')
    await dialog.locator('input[type=file]').setInputFiles(fileURLToPath(new URL('./fixtures/' + file, import.meta.url)))
    await dialog.getByRole('button', { name: 'Сохранить' }).click()
    await dialog.waitFor({ state: 'hidden' })
  }
  const preview = page.locator('.builder-preview-dialog')
  async function checkFrame(tag) {
    const media = preview.locator('.preview-stage .player-question-media ' + tag)
    await media.waitFor()
    await page.waitForFunction(tag => {
      const el = document.querySelector('.preview-stage .player-question-media ' + tag)
      return el?.videoWidth || el?.naturalWidth
    }, tag)
    const check = () => media.evaluate(el => {
      const rect = el.getBoundingClientRect()
      const view = el.closest('figure').getBoundingClientRect()
      return getComputedStyle(el).objectFit === 'contain' && rect.width > 0 && rect.height > 0 &&
        rect.left >= view.left && rect.right <= view.right && rect.top >= view.top && rect.bottom <= view.bottom
    })
    assert.ok(await check(), tag)
    assert.ok(await preview.evaluate(el => el.scrollWidth <= el.clientWidth))
    if (tag === 'video') {
      await preview.locator('.player-video-start').click()
      await page.waitForFunction(() => document.querySelector('.preview-stage video')?.currentTime > 0)
      assert.ok(await check())
      await media.evaluate(el => el.pause())
      assert.ok(await check())
    }
  }
  for (const swapped of [false, true]) {
    if (swapped) await prompt.locator('.attachment-swap').click()
    await page.getByRole('button', { name: 'Превью', exact: true }).click()
    await preview.getByRole('button', { name: 'Игрок', exact: true }).click()
    for (const [width, height] of [[1280, 720], [390, 844]]) {
      await page.setViewportSize({ width, height })
      await preview.getByRole('button', { name: 'Показать вопрос' }).click()
      await checkFrame(swapped ? 'video' : 'img')
      await preview.getByRole('button', { name: 'Показать ответ' }).click()
      await checkFrame(swapped ? 'img' : 'video')
    }
    await preview.getByRole('button', { name: 'Вернуться к редактированию' }).click()
    await page.setViewportSize({ width: 1280, height: 720 })
  }
  assert.deepEqual(errors, [])
})

async function assertDragIdle(area) {
  const idle = await area.evaluate(async el => {
    const request = window.requestAnimationFrame
    let frames = 0, mutations = 0
    const observer = new MutationObserver(records => { mutations += records.length })
    observer.observe(el, { subtree: true, attributes: true, childList: true, characterData: true })
    window.requestAnimationFrame = callback => { frames++; return request.call(window, callback) }
    try {
      for (let i = 0; i < 12; i++) await new Promise(resolve => request.call(window, resolve))
      const animations = el.getAnimations({ subtree: true }).filter(a => ['media-swap', 'topic-move'].includes(a.id))
      return { frames, mutations, animations: animations.length }
    } finally {
      window.requestAnimationFrame = request
      observer.disconnect()
    }
  })
  assert.deepEqual(idle, { frames: 0, mutations: 0, animations: 0 })
}

test('Отмена переноса медиа по Escape и потере фокуса не меняет вложения', async t => {
  const { page, editor, prompt, answer, swaps, attach } = await mediaEditor(t)
  const first = await attach(prompt, 'red')
  const source = await prompt.locator('.attachment-thumb').boundingBox()
  const target = await answer.locator('.attach-media').first().boundingBox()
  for (const reason of ['Escape', 'blur', 'visibilitychange']) {
    await page.mouse.move(source.x + 12, source.y + 12)
    await page.mouse.down()
    await page.mouse.move(target.x + 12, target.y + 12, { steps: 5 })
    await editor.locator('.drop-hint').waitFor()
    if (reason === 'Escape') await page.keyboard.press('Escape')
    else await page.evaluate(type => (type === 'blur' ? window : document).dispatchEvent(new Event(type)), reason)
    await page.mouse.up()
    await assertDragIdle(editor)
    assert.equal(swaps.length, 0)
    assert.equal(await editor.locator('.drop-hint, .moving').count(), 0)
    assert.equal(await prompt.locator('.attachment-thumb img').getAttribute('src'), first)
  }
})

test('Перетаскивание переносит и меняет вложения местами без повторной загрузки', { timeout: 30000 }, async t => {
  const { page, editor, prompt, answer, uploads, swaps, errors, attach } = await mediaEditor(t)
  const first = await attach(prompt, 'red')
  assert.equal(await prompt.locator('.attachment-drag .attachment-swap').count(), 1)
  assert.equal(await prompt.locator('.attachment-drag .attachment-remove').count(), 0)
  await prompt.locator('.attachment-thumb').dragTo(page.locator('#editor-prompt'), { steps: 8 })
  assert.equal(await prompt.locator('.attachment-thumb img').getAttribute('src'), first)
  assert.equal(await page.locator('.builder-media-dialog').count(), 0)
  await prompt.locator('.attachment-thumb').dragTo(answer.locator('[data-media-side] .attach-media'), { steps: 10 })
  assert.equal(await answer.locator('.attachment-thumb img').getAttribute('src'), first)
  assert.equal(swaps.length, 1)
  const second = await attach(prompt, 'blue')
  assert.notEqual(first, second)
  await answer.locator('.attachment-settings').dragTo(prompt.locator('.attachment-settings'))
  await prompt.locator('img[src="' + first + '"]').waitFor()
  assert.equal(await answer.locator('.attachment-thumb img').getAttribute('src'), second)
  assert.equal(swaps.length, 2)
  const active = () => editor.evaluate(el => el.getAnimations({ subtree: true }).filter(a => a.id === 'media-swap').length)
  // Swap again before the previous animation ends. Only the current pair should move.
  for (let i = 0; i < 8; i++) {
    await answer.locator('.attachment-swap').press('Enter')
    await answer.locator('img[src="' + (i % 2 ? second : first) + '"]').waitFor()
    assert.ok(await active() <= 2)
  }
  await editor.evaluate(el => Promise.all(el.getAnimations({ subtree: true }).filter(a => a.id === 'media-swap').map(a => a.finished)))
  assert.equal(await active(), 0)
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await answer.locator('.attachment-swap').press('Enter')
  await answer.locator('img[src="' + first + '"]').waitFor()
  assert.equal(await active(), 0)
  await assertDragIdle(editor)
  assert.equal(swaps.length, 11)
  assert.equal(new Set(swaps).size, 11)
  assert.equal(uploads.length, 2)
  assert.equal(await editor.locator('.drop-hint, .moving, .attachment-drag[style*="transform"]').count(), 0)
  assert.deepEqual(errors, [])
  await answer.locator('.attachment-settings').click()
  await page.locator('.builder-media-dialog').waitFor()
})

test('Викторина на телефоне отменяет жест и останавливает отрисовку после обмена', { timeout: 20000 }, async t => {
  const { page, editor, prompt, answer, swaps, errors, attach } = await mediaEditor(t, true)
  await editor.locator('.quiz-editor').waitFor()
  const first = await attach(prompt, 'red')
  const second = await attach(answer, 'blue')
  await editor.evaluate(el => el.scrollIntoView({ block: 'center' }))
  const from = await prompt.locator('.attachment-thumb').boundingBox()
  const to = await answer.locator('.attachment-settings').boundingBox()
  const client = await page.context().newCDPSession(page)
  const touch = (type, box) => client.send('Input.dispatchTouchEvent', {
    type, touchPoints: box ? [{ x: box.x + 15, y: box.y + 15 }] : [],
  })
  for (const stop of ['touchCancel', 'touchEnd']) {
    await touch('touchStart', from)
    await touch('touchMove', to)
    await editor.locator('.drop-hint').waitFor()
    await touch(stop)
    await editor.locator('.drop-hint').waitFor({ state: 'hidden' })
    if (stop === 'touchCancel') assert.equal(swaps.length, 0)
  }
  await answer.locator('img[src="' + first + '"]').waitFor()
  assert.equal(await prompt.locator('.attachment-thumb img').getAttribute('src'), second)
  await editor.evaluate(el => Promise.all(el.getAnimations({ subtree: true }).filter(a => a.id === 'media-swap').map(a => a.finished)))
  await assertDragIdle(editor)
  assert.equal(swaps.length, 1)
  await editor.getByRole('textbox', { name: 'Вариант 1', exact: true }).fill('Верный вариант')
  await editor.getByRole('radio', { name: 'Правильный вариант 1' }).check()
  const solution = editor.getByRole('textbox', { name: 'Правильный ответ', exact: true })
  await solution.evaluate(input => {
    input.focus()
    input.setSelectionRange(0, 6)
    input.dispatchEvent(new Event('select'))
  })
  const saved = page.waitForResponse(r => r.request().method() === 'PATCH' &&
    r.request().postDataJSON().payload?.textStyles?.answer?.length)
  await editor.getByRole('group', { name: 'Форматирование поля «Правильный ответ»' })
    .getByRole('button', { name: 'Жирный' }).tap()
  const view = await (await saved).json()
  const question = view.draft.topics.flatMap(topic => topic.questions).find(card => card.answer === 'Верный вариант')
  assert.equal(question.quiz.options[question.quiz.correct], question.answer)
  assert.deepEqual(question.textStyles.answer, [{ start: 0, end: 6, styles: ['bold'] }])
  assert.deepEqual(errors, [])
})

test('Избранное доступно только в общем пуле и ограничено четырьмя местами на раунд', { timeout: 25000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(4000)
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.wizard-steps button').nth(2).click()
  const dialog = page.locator('.topic-rules-dialog')
  const open = async index => {
    await page.locator('.topic-gear').nth(index).click()
    await dialog.waitFor()
  }
  const favorite = dialog.getByRole('button', { name: 'Гарантированно' })
  const random = dialog.getByRole('button', { name: 'Случайно' })
  await open(0)
  assert.equal(await favorite.count(), 0)
  await dialog.getByText('Отмена').click()
  await page.locator('.topic-mode').getByText('Общий пул').click()
  await page.locator('.favorite-count').waitFor()
  await page.locator('.add-topic').click()
  await page.locator('#topic-field-4').fill('Запасная тема')
  for (let i = 0; i < 4; i++) {
    await open(i)
    assert.equal(await random.getAttribute('aria-pressed'), 'true')
    await favorite.click()
    assert.equal(await favorite.getAttribute('aria-pressed'), 'true')
    assert.equal(await dialog.locator('.draw-count').textContent(), (i + 1) + ' из 4')
    await dialog.getByText('Сохранить').click()
    await dialog.waitFor({ state: 'hidden' })
  }
  assert.equal(await page.locator('.favorite-star').count(), 4)
  await page.setViewportSize({ width: 375, height: 667 })
  await open(4)
  assert.equal(await favorite.isDisabled(), true)
  assert.equal(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth), true)
  assert.equal(await favorite.evaluate(el => el.scrollWidth <= el.clientWidth), true)
  const reserve = dialog.getByRole('button',{name:'Не попадёт'})
  await reserve.click()
  await dialog.getByText('Сохранить').click()
  await dialog.waitFor({state:'hidden'})
  await page.getByText('Вне раундов',{exact:true}).waitFor()
  await open(4)
  assert.equal(await reserve.getAttribute('aria-pressed'),'true')
  await dialog.getByText('Отмена').click()
  await page.locator('.topic-eye').first().click()
  await page.getByText('Избранное · 3 из 4').waitFor()
  await open(4)
  assert.equal(await favorite.isEnabled(), true)
  await favorite.click()
  await dialog.getByText('Сохранить').click()
  await page.getByText('Избранное · 4 из 4').waitFor()
  assert.equal(await page.locator('#topic-field-0').isVisible(), false)
  await page.getByRole('button', { name: 'Отображать скрытые темы' }).click()
  await open(0)
  await dialog.getByRole('checkbox', { name: /Скрыть тему/ }).uncheck()
  assert.equal(await dialog.getByText('Сохранить').isDisabled(), true)
  await random.click()
  await dialog.getByText('Сохранить').click()
  await dialog.waitFor({ state: 'hidden' })
  assert.equal(await page.locator('.favorite-star').count(), 4)
  await page.locator('.wizard-steps button').nth(3).click()
  const star = page.locator('.selection-grid .topic-card-name .favorite-star').first()
  const gap = await star.evaluate(el => {
    const name = document.createRange()
    name.selectNodeContents(el.parentElement.lastChild)
    return name.getBoundingClientRect().left - el.getBoundingClientRect().right
  })
  assert.ok(gap >= 2 && gap <= 4, `Отступ после звезды — ${gap}px`)
})

test('Размер раунда меняет число полей и лимит избранного, сохраняется при возврате', async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ viewport: { width: 1280, height: 720 } })
  page.setDefaultTimeout(4000)
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.route-create').click()
  await page.getByPlaceholder('Вечер викторин').fill('Кино и музыка')
  const sizes = page.getByRole('group', { name: 'Тем в раунде' }).locator('button')
  assert.deepEqual(await sizes.allTextContents(), ['2', '3', '4', '5', '6'])
  assert.equal(await sizes.nth(2).getAttribute('aria-pressed'), 'true')
  await sizes.last().click()
  await page.getByText('18 тем · 90 вопросов').waitFor()
  const counts = page.getByRole('group', { name: 'Вопросов в теме' }).locator('button')
  assert.deepEqual(await counts.allTextContents(), ['3','4','5','6','7'])
  await counts.last().click()
  await page.getByText('18 тем · 126 вопросов').waitFor()
  assert.equal(await page.locator('.size-cells i').count(), 42)
  await page.locator('.size-stub').getByText('42 вопроса за раунд').waitFor()
  await page.locator('.next-rounds').click()
  await page.locator('.next-final').click()
  await page.locator('#topic-field-5').waitFor()
  assert.equal(await page.locator('.topic-slot').count(), 6)
  await page.locator('.topic-mode').getByText('Общий пул').click()
  await page.getByText('Избранное · 0 из 18').waitFor()
  await page.locator('.wizard-steps button').first().click()
  assert.equal(await counts.last().getAttribute('aria-pressed'), 'true')
  assert.equal(await sizes.last().getAttribute('aria-pressed'), 'true')
  await sizes.first().click()
  await page.locator('.next-rounds').click()
  await page.locator('.next-final').click()
  await page.getByText('Избранное · 0 из 6').waitFor()
  assert.equal(await page.locator('.topic-slot').count(), 6)
})

test('Ошибка загрузки остаётся на экране после закрытия уведомления и исчезает при повторе', { timeout: 25000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const host = await browser.newPage({ reducedMotion: 'no-preference' })
  await host.addInitScript(() => {
    window.ticketMotion = []
    document.addEventListener('animationstart', ({ animationName, target }) => {
      if (animationName === 'ticket-tear') window.ticketMotion.push(target.closest('.upload-ticket').classList.contains('failed') ? 'failed' : 'ready')
      if (animationName === 'ticket-open') window.ticketMotion.push(target.matches('.lobby-shell') ? 'lobby' : 'upload')
      if (animationName === 'page-slide' && target.matches('.upload-panel,.lobby-shell,.upload-ticket')) window.ticketMotion.push('slide')
    })
  })
  host.setDefaultTimeout(5000)
  await host.goto(url.href)
  await host.getByRole('heading', { name: 'Игровой пак' }).waitFor()
  const input = host.locator('main > input[type=file]')
  const broken = { name: 'bad.zip', mimeType: 'application/zip', buffer: Buffer.from('not zip') }
  await input.setInputFiles(broken)
  const inline = host.locator('.upload-panel .upload-error')
  await inline.waitFor()
  await host.locator('.upload-ticket').waitFor({ state: 'detached' })
  assert.match(await inline.innerText(), /bad\.zip/)
  const toast = host.locator('.ui-toast').filter({ hasText: 'прочитать ZIP' })
  await inline.getByRole('button', { name: 'Скрыть ошибку загрузки' }).click()
  assert.equal(await inline.count(), 0)
  assert.equal(await toast.isVisible(), true)
  await input.setInputFiles(broken)
  await inline.waitFor()
  await host.locator('.upload-ticket').waitFor({ state: 'detached' })
  await toast.getByRole('button', { name: 'Закрыть сообщение' }).click()
  assert.match(await inline.innerText(), /прочитать ZIP/)
  await input.setInputFiles(fileURLToPath(pack))
  await host.locator('.lobby-panel').waitFor()
  await host.locator('.upload-ticket').waitFor({ state: 'detached' })
  assert.equal(await host.locator('.upload-error').count(), 0)
  await input.setInputFiles(broken)
  await host.locator('.lobby-panel .upload-error').waitFor()
  await host.getByRole('button', { name: 'Скрыть ошибку загрузки' }).click()
  assert.equal(await host.locator('.upload-error').count(), 0)
  await host.locator('.upload-ticket').waitFor({ state: 'detached' })
  assert.deepEqual(await host.evaluate(() => window.ticketMotion), [
    'failed', 'upload', 'failed', 'upload', 'ready', 'lobby', 'failed', 'lobby',
  ])
})

test('Билет загрузки можно отменить и повторить импорт без анимации', { timeout: 20000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const host = await browser.newPage({ viewport: { width: 360, height: 650 } })
  host.setDefaultTimeout(5000)
  await host.goto(url.href)
  await host.locator('.upload-drop').waitFor()
  const input = host.locator('main > input[type=file]')
  let release
  const hold = new Promise(resolve => { release = resolve })
  await host.route('**/api/v1/rooms', async route => {
    await hold
    await route.abort()
  }, { times: 1 })
  try {
    await input.setInputFiles(fileURLToPath(pack))
    const ticket = host.locator('.upload-ticket')
    await ticket.getByRole('progressbar').waitFor()
    assert.ok(await ticket.evaluate(el => el.scrollWidth <= el.clientWidth))
    const masks = await ticket.locator('.upload-stub, .upload-progress ol').evaluateAll(
      parts => parts.map(part => getComputedStyle(part).maskImage))
    assert.equal(masks.length, 2)
    for (const mask of masks) assert.equal(mask.match(/radial-gradient/g)?.length, 2)
    assert.notEqual(masks[0], masks[1])
    await ticket.getByRole('button', { name: 'Отменить' }).click()
    await host.locator('.upload-drop').waitFor()
    assert.equal(await host.locator('.upload-error').count(), 0)
  } finally {
    release()
  }
  await host.emulateMedia({ reducedMotion: 'reduce' })
  await input.setInputFiles(fileURLToPath(pack))
  await host.locator('.lobby-panel').waitFor()
  await host.locator('.upload-ticket').waitFor({ state: 'detached' })
  assert.equal(await host.evaluate(() => document.getAnimations().some(a => a.animationName?.startsWith('ticket-'))), false)
})

test('Поздняя отмена не теряет ответ завершившегося импорта', { timeout: 15000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const host = await browser.newPage()
  host.setDefaultTimeout(5000)
  await host.addInitScript(() => {
    const send = XMLHttpRequest.prototype.send
    XMLHttpRequest.prototype.send = function (body) {
      const result = send.call(this, body)
      // Playwright holds the request before Chromium reports the end of the upload.
      if (body instanceof File) this.upload.dispatchEvent(new ProgressEvent('load'))
      return result
    }
  })
  let release
  const hold = new Promise(resolve => { release = resolve })
  let finished
  const prepared = new Promise(resolve => { finished = resolve })
  await host.route('**/api/v1/rooms', async route => {
    const response = await route.fetch()
    finished()
    await hold
    await route.fulfill({ response })
  })
  await host.goto(url.href)
  await host.locator('.upload-drop').waitFor()
  try {
    await host.locator('main > input[type=file]').setInputFiles({
      name: 'bad.zip', mimeType: 'application/zip', buffer: Buffer.from('broken'),
    })
    await prepared
    const cancel = host.getByRole('button', { name: 'Отменить' })
    const reply = host.waitForResponse(response => response.request().method() === 'DELETE')
    await cancel.click()
    assert.equal((await reply).status(), 404)
    await host.locator('.upload-footer button:enabled').waitFor()
  } finally {
    release()
  }
  await host.locator('.upload-panel .upload-error').waitFor()
})

test('Кнопка добавления занимает место поля внутри сетки тем', { timeout: 20000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(4000)
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.wizard-steps button').nth(2).click()
  const add = page.locator('.topic-grid .add-topic')
  const fields = page.locator('.topic-grid input')
  const number = page.locator('#next-topic-number')
  for (const pool of [false, true]) {
    if (pool) await page.locator('.topic-mode button').last().click()
    await page.locator(pool ? '.topic-grid.pool' : '.topic-grid:not(.pool)').waitFor()
    for (const width of [1400, 981, 720, 375, 320]) {
      await page.setViewportSize({ width, height: 800 })
      const button = await add.boundingBox()
      const field = await fields.last().boundingBox()
      assert.equal(await number.innerText(), 'Тема ' + (await fields.count() + 1))
      const caption = await number.boundingBox()
      if (pool || width <= 520) {
        assert.equal(caption.x, button.x)
        assert.ok(caption.y + caption.height <= button.y)
      } else {
        assert.ok(caption.x + caption.width <= button.x)
        assert.equal(caption.y + caption.height / 2, button.y + button.height / 2)
      }
      assert.equal(await add.evaluate(el => getComputedStyle(el).textAlign), 'center')
      assert.ok(Math.abs(button.width - field.width) < 1)
      assert.equal(button.height, field.height)
      if (!pool) assert.equal(button.x, field.x)
      assert.ok(await add.evaluate(el => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight))
    }
    const count = await fields.count()
    await page.locator('.topic-grip').last().press('ArrowDown')
    await add.click()
    await fields.nth(count).waitFor()
    assert.equal(await fields.count(), count + 1)
    assert.equal(await number.innerText(), 'Тема ' + (count + 2))
    assert.equal(await fields.last().inputValue(), '')
    assert.ok(await add.evaluate(el => el.closest('.topic-grid').lastElementChild.contains(el)))
  }
})

test('Перенос тем сохраняет общий порядок для раунда и пула, отмена не записывает правку', { timeout: 20000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ hasTouch: true })
  page.setDefaultTimeout(4000)
  const moves = []
  page.on('request', req => {
    if (req.method() === 'PATCH' && req.postDataJSON().type === 'reorderTopics') moves.push(req.postDataJSON())
  })
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  const steps = page.locator('.wizard-steps button')
  await steps.nth(2).click()
  const grips = page.locator('.topic-grip')
  const inputs = page.locator('.topic-slot input')
  const names = () => inputs.evaluateAll(fields => fields.map(input => input.value))
  const settled = async () => {
    await page.locator('.topic-grid').evaluate(async grid => {
      await Promise.all(grid.getAnimations({ subtree: true }).filter(a => a.id === 'topic-move').map(a => a.finished))
    })
  }
  await grips.first().waitFor()
  const [a,b,c,d] = await names()
  await inputs.first().fill(a + '!')
  await grips.first().dragTo(inputs.nth(2), { steps: 8 })
  await page.waitForFunction(value => document.querySelector('#topic-field-2').value === value, a + '!')
  await settled()
  assert.deepEqual(await names(), [b,c,a + '!',d])
  await page.locator('.topic-mode').getByText('Общий пул').click()
  await page.locator('.favorite-count').waitFor()
  await page.setViewportSize({ width: 390, height: 800 })
  const before = await names()
  const client = await page.context().newCDPSession(page)
  const from = await grips.first().boundingBox()
  const to = await inputs.nth(1).boundingBox()
  const touch = (type, box) => client.send('Input.dispatchTouchEvent', {
    type, touchPoints: box ? [{ x: box.x + 12, y: box.y + 12 }] : [],
  })
  for (const stop of ['touchCancel','touchEnd']) {
    await touch('touchStart', from)
    await touch('touchMove', to)
    await page.locator('.topic-target').waitFor()
    await touch(stop)
    await page.locator('.topic-moving').waitFor({ state: 'detached' })
    if (stop === 'touchCancel') assert.equal(moves.length, 1)
  }
  await page.waitForFunction(value => document.querySelector('#topic-field-1').value === value, before[0])
  await settled()
  assert.deepEqual(await names(), [before[1],before[0],...before.slice(2)])
  assert.equal(moves.length, 2)
  await page.locator('.topic-mode').getByText('По раундам').click()
  await page.locator('.rounds').waitFor()
  assert.deepEqual(await names(), [c,b,a + '!',d])
  await page.locator('.add-topic').click()
  await inputs.nth(4).waitFor()
  await grips.nth(3).press('ArrowDown')
  await page.waitForFunction(value => document.querySelector('#topic-field-4').value === value, d)
  await settled()
  assert.deepEqual(await names(), [c,b,a + '!', '',d])
  assert.equal(await grips.nth(4).evaluate(el => el === document.activeElement), true)
  await grips.nth(4).press('ArrowUp')
  await page.waitForFunction(value => document.querySelector('#topic-field-3').value === value, d)
  await settled()
  const grid = page.locator('.topic-grid')
  // Repeat before the previous animation finishes. Only the adjacent pair should move.
  for (let i = 0; i < 8; i++) {
    await grips.nth(i % 2).press(i % 2 ? 'ArrowUp' : 'ArrowDown')
    await page.waitForFunction(value => document.querySelector('#topic-field-0').value === value, i % 2 ? c : b)
    assert.ok(await grid.evaluate(el => el.getAnimations({ subtree: true }).filter(a => a.id === 'topic-move').length) <= 2)
  }
  await settled()
  await assertDragIdle(grid)
  assert.equal(moves.length, 12)
  assert.equal(new Set(moves.map(edit => edit.operationId)).size, 12)
  const writes = moves.length
  await page.setViewportSize({ width: 390, height: 400 })
  await grips.first().evaluate(el => el.scrollIntoView({ block: 'center' }))
  const grip = await grips.first().boundingBox()
  await page.mouse.move(grip.x + 10, grip.y + 10)
  await page.mouse.down()
  const initialY = await page.evaluate(() => scrollY)
  await page.mouse.move(170, 335, { steps: 4 })
  await page.waitForFunction(y => scrollY > y && document.querySelector('.topic-grid').getBoundingClientRect().bottom <= innerHeight - 52, initialY)
  await assertDragIdle(grid)
  await page.keyboard.press('Escape')
  await page.mouse.up()
  assert.equal(await grid.locator('.topic-moving,.topic-target').count(), 0)
  await assertDragIdle(grid)
  assert.equal(moves.length, writes)
  await page.locator('.next-rounds').click()
  await page.locator('.round-selection button').first().click()
  await page.locator('.topic-card-name').first().waitFor()
  assert.equal(await grips.count(), 0)
  assert.deepEqual(await page.locator('.topic-card-name').allTextContents(), [c,b,a + '!',d])
})

test('Метки темы учитывают медиа на обеих сторонах и обновляются при переносе', async t => {
  const { page, answer, prompt, attach } = await mediaEditor(t)
  await attach(answer, 'blue')
  const list = page.locator('.selection-grid:not(.round-selection)')
  await page.locator('.back-to-matrix').click()
  await list.waitFor()
  await list.getByRole('img', { name: 'Фото · В ответах (1)', exact: true }).waitFor()
  await list.locator('button').first().click()
  await answer.locator('.attachment-swap').click()
  await prompt.locator('.attachment-thumb').waitFor()
  await page.locator('.back-to-matrix').click()
  const photo = list.getByRole('img', { name: 'Фото · В вопросах (1)', exact: true })
  await photo.waitFor()
  assert.equal(await list.getByRole('img', { name: /Фото.*В ответах/ }).count(), 0)
  await page.locator('.wizard-steps button').nth(2).click()
  await page.locator('.topic-mode').getByText('Общий пул').click()
  await page.locator('.favorite-count').waitFor()
  await page.locator('.wizard-steps button').nth(3).click()
  await photo.waitFor()
  await photo.click()
  await prompt.locator('.attachment-thumb').waitFor()
  assert.equal(await page.locator('.builder-media-dialog').count(), 0)
})

test('Метки тем различают типы, считают вопросы и помещаются в карточку', async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(5000)
  // Simulate media metadata on the imported draft without shipping large recordings.
  await page.route('**/api/v1/drafts/import', async route => {
    const response = await route.fetch({ data: await readFile(pack) })
    const view = await response.json()
    const [mixed, audio, photos, text] = view.draft.topics
    mixed.name = 'Назад в 90-е'
    audio.name = 'Саундтреки'
    photos.name = 'Города мира'
    photos.hidden = true
    text.name = 'Логика'
    const add = (topic, ...types) => types.forEach((promptMime, i) => {
      Object.assign(topic.questions[i], { promptPhoto: 'file-' + i, promptMime })
    })
    add(mixed, 'image/jpeg', 'audio/wav', 'video/mp4', 'audio/ogg')
    Object.assign(mixed.questions[0], { answerPhoto: 'solution', answerMime: 'video/webm' })
    Object.assign(mixed.questions[1], { answerPhoto: 'audio-solution', answerMime: 'audio/mpeg' })
    add(audio, 'audio/mpeg')
    add(photos, undefined, 'image/png')
    Object.assign(text.questions[0], { answerPhoto: 'solution', answerMime: 'video/webm' })
    await route.fulfill({ response, json: view })
  })
  const requests = []
  page.on('request', req => { if (req.url().includes('/drafts/') && req.url().includes('/assets/')) requests.push(req.url()) })
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.wizard-steps button').nth(3).click()
  await page.locator('.round-selection button').first().click()
  const grid = page.locator('.selection-grid:not(.round-selection)')
  await grid.waitFor()
  assert.equal(await grid.getByRole('button', { name: /Города мира/ }).count(), 0)
  const hiddenTopics = page.getByRole('button', { name: 'Отображать скрытые темы' })
  await hiddenTopics.click()
  await grid.getByRole('button', { name: /Города мира/ }).waitFor()
  assert.deepEqual(await grid.locator('button').evaluateAll(cards => cards.map(card =>
    Array.from(card.querySelectorAll('.topic-media span'), mark => mark.title))), [
    ['Аудио · В вопросах (2) · В ответах (1)', 'Видео · В вопросах (1) · В ответах (1)', 'Фото · В вопросах (1)'],
    ['Аудио · В вопросах (1)'], ['Фото · В вопросах (2)'], ['Видео · В ответах (1)'],
  ])
  for (const width of [1180, 768, 390, 320]) {
    await page.setViewportSize({ width, height: 800 })
    assert.ok(await grid.locator('button').evaluateAll(cards => cards.every(card => {
      const strip = card.querySelector('.topic-media')
      return card.scrollWidth <= card.clientWidth && card.scrollHeight <= card.clientHeight &&
        (!strip || strip.getBoundingClientRect().right <= card.querySelector('strong').getBoundingClientRect().left)
    })))
  }
  await hiddenTopics.click()
  assert.equal(await grid.getByRole('button', { name: /Города мира/ }).count(), 0)
  assert.deepEqual(requests, [])
})

test('Панель вопросов меняет ширину только при переходе между тремя и четырьмя колонками', async t => {
  const { page, errors } = await mediaEditor(t)
  const panel = page.locator('.question-layout > aside')
  const changes = await panel.evaluate(async el => {
    const title = el.querySelector('h2')
    const frame = () => new Promise(resolve => requestAnimationFrame(resolve))
    title.style.width = '151px'
    await frame()
    await frame()
    let writes = 0
    const observer = new MutationObserver(records => { writes += records.length })
    observer.observe(el, { attributes: true })
    const results = []
    try {
      for (const width of [110, 151, 151.5, 203, 152, 151]) {
        title.style.width = width + 'px'
        await frame()
        await frame()
        const columns = getComputedStyle(el.querySelector('.steps')).gridTemplateColumns.split(' ').length
        results.push([el.offsetWidth, columns, writes])
      }
    } finally {
      observer.disconnect()
    }
    return results
  })
  assert.deepEqual(changes, [
    [185, 3, 0], [185, 3, 0], [237, 4, 1], [237, 4, 1], [237, 4, 1], [185, 3, 2],
  ])
  await assertDragIdle(panel)
  assert.deepEqual(errors, [])
})

test('Без свободной темы разминка остаётся выключенной и видна подсказка', async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(5000)
  await page.goto(url.href)
  await page.locator('.upload-drop').waitFor()
  const response = await page.request.post(url.origin + '/api/v1/rooms', { data: await readFile(pack) })
  assert.deepEqual((await response.json()).game.warmupTopics, [])
  await page.getByRole('button', { name: 'Настройки лобби' }).click()
  await page.getByText('Разминка и финал', { exact: true }).click()
  const toggle = page.getByRole('switch', { name: 'Провести разминку' })
  assert.ok(await toggle.isDisabled())
  await page.getByText('Добавьте в конструкторе тему в раздел «Разминка»', { exact: false }).waitFor()
  assert.equal(await toggle.isChecked(), false)
})

test('Условие ×2 сохраняется после закрытия настроек темы', async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const editor = await browser.newPage()
  editor.setDefaultTimeout(5000)
  await editor.goto(url.href)
  await editor.getByRole('button', { name: 'Конструктор' }).click()
  await editor.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await editor.locator('.wizard-steps button').nth(2).click()
  const open = async () => {
    await editor.locator('.topic-gear').first().click()
    await editor.getByRole('button', { name: /Особые условия/ }).click()
  }
  await open()
  const double = editor.getByRole('switch', { name: 'Двойная цена' })
  await double.check()
  await editor.locator('.topic-rules-dialog .primary').click()
  await editor.locator('.topic-rules-dialog').waitFor({ state: 'hidden' })
  await open()
  assert.equal(await double.isChecked(), true)
})

test('Лимит пула учитывает скрытые раунды и пустые сохранённые темы', { timeout: 20000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(5000)
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.wizard-steps button').nth(2).click()
  await page.locator('.topic-grip').first().waitFor()
  const archived = crypto.randomUUID()
  const reusable = crypto.randomUUID()
  // Synthesize a full draft with a gap before a reusable row and a hidden round.
  await page.route('**/api/v1/drafts/*', async route => {
    const body = route.request().postDataJSON()
    if (body.type !== 'setTopicMode') return route.continue()
    const response = await route.fetch()
    const view = await response.json()
    view.draft.hiddenRounds = [archived]
    view.draft.topics = Array.from({ length: 200 }, (_, i) => ({
      id: i === 199 ? reusable : crypto.randomUUID(), name: i === 199 ? '' : 'Тема ' + i,
      roundId: i === 0 ? archived : null, poolSlot: i, hidden: i > 0 && i < 199, questions: [],
    }))
    await route.fulfill({ response, json: view })
  })
  await page.locator('.topic-mode button').last().click()
  await page.locator('#topic-field-199').waitFor()
  assert.equal(await page.locator('.topic-slot').count(), 200)
  assert.ok(await page.locator('#topic-field-0').isDisabled())
  assert.ok(await page.locator('.add-topic').isDisabled())
  await page.getByText('Вставить список…').click()
  await page.locator('.paste-dialog textarea').fill('Весна, Осень')
  assert.equal(await page.locator('.paste-preview li').count(), 1)
  const sent = page.waitForRequest(req => req.method() === 'PATCH' && req.postDataJSON().type === 'upsertTopics')
  await page.route('**/api/v1/drafts/*', route => route.abort())
  await page.locator('.paste-dialog .primary').click()
  const [edit] = (await sent).postDataJSON().payload.topics
  assert.equal(edit.slot, 199)
  assert.equal(edit.topicId, reusable)
})

test('Единые темы распределяются из пула, переносятся на вкладку и сохраняют ручные границы', { timeout: 30000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ hasTouch: true })
  page.setDefaultTimeout(5000)
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.round-options button').first().click()
  await page.locator('.wizard-steps button').nth(2).click()
  const pool = page.locator('.topic-mode button').last()
  const rounds = page.locator('.topic-mode button').first()
  const tabs = page.locator('[data-round-id]')
  const inputs = page.locator('.topic-slot input')
  const grips = page.locator('.topic-grip')
  const names = () => inputs.evaluateAll(fields => fields.map(input => input.value))
  await tabs.nth(2).waitFor()
  const guide = page.getByRole('complementary', { name: 'Как устроены раунды' })
  await guide.getByText('Перенос между раундами').waitFor()
  assert.equal(await guide.locator('strong').first().textContent(), '4 темы')
  const guideBox = await guide.locator('.topic-guide').boundingBox()
  const nextRound = await guide.locator('.next-rounds').boundingBox()
  assert.ok(nextRound.y > guideBox.y + guideBox.height)
  const quotas = guide.locator('.guide-values b')
  assert.deepEqual(await quotas.allTextContents(), ['3','2','2'])
  await tabs.nth(2).click()
  await guide.getByText('Раунд 3 · вопросы на тему').waitFor()
  assert.deepEqual(await quotas.allTextContents(), ['0','2','5'])
  await tabs.first().click()
  await guide.getByText('Раунд 1 · вопросы на тему').waitFor()
  const [a,b,c,d] = await names()
  await pool.click()
  await inputs.nth(11).waitFor()
  for (let i = 4; i < 10; i++) await inputs.nth(i).fill(String(i+1))
  await rounds.click()
  await tabs.first().waitFor()
  assert.deepEqual(await names(), [a,b,c,d])
  await pool.click()
  await inputs.nth(11).waitFor()
  await grips.nth(3).press('ArrowDown')
  await page.waitForFunction(() => document.querySelector('#topic-field-3').value === '5')
  await rounds.click()
  await tabs.first().waitFor()
  assert.deepEqual(await names(), [a,b,c,'5'])
  const moved = page.waitForResponse(r => r.request().method() === 'PATCH' && r.request().postDataJSON().type === 'moveTopic')
  await grips.nth(1).dragTo(tabs.nth(2), { steps: 8 })
  const data = await (await moved).json()
  assert.ok(data.draft.topics.find(t => t.name === b).questions.length)
  await page.getByText('Перейти', { exact: true }).waitFor()
  assert.deepEqual(await names(), [a,c,'5',''])
  await page.getByText('Перейти', { exact: true }).click()
  await page.locator('[data-round-id].current').filter({ hasText: 'Раунд 3' }).waitFor()
  assert.deepEqual(await names(), ['8','9','10',b])
  await pool.click()
  await inputs.nth(11).waitFor()
  assert.deepEqual(await names(), [a,c,'5',d,'6','7','8','9','10',b,'',''])
  await rounds.click()
  await tabs.first().waitFor()
  assert.deepEqual(await names(), [a,c,'5',''])
  await page.setViewportSize({width:390,height:780})
  await grips.first().press('Enter')
  await page.locator('.round-destinations button').nth(1).click()
  await page.locator('.round-destinations').waitFor({state:'detached'})
  assert.deepEqual(await names(), [c,'5','',''])
  await tabs.nth(1).click()
  await page.waitForFunction(value => document.querySelector('#topic-field-3').value === value,a)
  assert.deepEqual(await names(), [d,'6','7',a])
  // A touch drop on the first tab must move the existing card, even with a pending rename.
  await inputs.first().fill(d + '!')
  await tabs.first().scrollIntoViewIfNeeded()
  const from = await grips.first().boundingBox()
  const to = await tabs.first().boundingBox()
  const client = await page.context().newCDPSession(page)
  const touch = (type, box) => client.send('Input.dispatchTouchEvent', {
    type, touchPoints: box ? [{ x: box.x + box.width / 2, y: box.y + box.height / 2 }] : [],
  })
  await touch('touchStart', from)
  await touch('touchMove', to)
  await page.locator('[data-round-id].topic-target').waitFor()
  await touch('touchEnd')
  await page.waitForFunction(() => document.querySelector('#topic-field-0').value === '6')
  assert.deepEqual(await names(), ['6','7',a,''])
  await tabs.first().click()
  await page.waitForFunction(value => document.querySelector('#topic-field-2').value === value, d + '!')
  assert.deepEqual(await names(), [c,'5',d + '!',''])
  // Another tab switches to the pool while the transfer dialog is open.
  await grips.first().press('Enter')
  const endpoint = new URL('/api/v1/drafts/' + data.draftId, page.url()).href
  const current = await (await page.request.get(endpoint)).json()
  const change = await page.request.patch(endpoint, { data: {
    operationId: crypto.randomUUID(), baseRevision: current.revision, type: 'setTopicMode', payload: { mode: 'sharedPool' },
  } })
  assert.ok(change.ok(), await change.text())
  await page.locator('.round-destinations button').nth(1).click()
  await page.getByRole('button', { name: 'Сравнить версии' }).click()
  await page.getByRole('button', { name: 'Открыть версию сервера' }).click()
  await page.locator('.favorite-count').waitFor()
  assert.equal(await page.locator('.round-destinations').count(), 0)
})

test('Счётчик ZIP следует за подтверждёнными записями и ждёт закрытия файла', { timeout: 20000 }, async t => {
  const { page, prompt, answer, attach, errors } = await mediaEditor(t, false, false, true)
  await attach(prompt, '#a33')
  await attach(answer, '#335')
  // Deliver the actual ZIP in three chunks, ending at the two media boundaries and EOF.
  await page.evaluate(() => {
    const send = window.fetch
    let ends
    window.fetch = async (...args) => {
      const response = await send(...args)
      if (String(args[0]).endsWith('/exports')) ends = (await response.clone().json()).fileEnds
      if (!String(args[0]).includes('/exports/')) return response
      const bytes = new Uint8Array(await response.arrayBuffer())
      return new Response(new ReadableStream({
        start(controller) {
          controller.enqueue(bytes.slice(0, ends[0]))
          controller.enqueue(bytes.slice(ends[0], ends[1]))
          controller.enqueue(bytes.slice(ends[1]))
          controller.close()
        },
      }), { headers: response.headers })
    }
  })
  await page.locator('.archive-button').click()
  await page.locator('.archive-cover .download').click()
  const panel = page.locator('.archive-panel')
  for (let n = 0; n <= 3; n++) {
    await page.waitForFunction(index => window.pendingWrite === index, n)
    await panel.getByText('Записано файлов ' + n + ' из 3').waitFor()
    const percent = Number(await panel.getByRole('progressbar').getAttribute('aria-valuenow'))
    if (n === 0) assert.equal(percent, 0)
    else if (n === 3) assert.equal(percent, 99)
    else assert.ok(percent > 0 && percent < 99)
    await page.evaluate(() => window.acknowledge())
  }
  await panel.getByText('Архив сохранён').waitFor()
  assert.equal(await panel.getByRole('progressbar').getAttribute('aria-valuenow'), '100')
  await panel.getByText(/Готово · 3 файла/).waitFor()
  await page.locator('.settled.finished .archive-ticket').waitFor()
  await panel.getByRole('button', { name: 'Готово' }).click()
  await panel.waitFor({ state: 'detached' })
  assert.deepEqual(errors, [])
})

test('Черновик с незаполненной запасной темой запускается, справка пула вынесена из списка', { timeout: 30000 }, async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(5000)
  await page.addInitScript(() => { window.showSaveFilePicker = undefined })
  await page.goto(url.href)
  const button = name => page.getByRole('button', { name, exact: true })
  await button('Конструктор').click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.wizard-steps button').nth(2).click()
  await page.locator('.topic-mode').getByText('Общий пул').click()
  const help = page.getByRole('complementary', { name: 'Как работает общий пул' })
  await help.getByText(/Минимум 4 темы без повторов/).waitFor()
  assert.equal(await page.locator('.topic-panel').getByText(/Минимум 4 темы/).count(), 0)
  assert.deepEqual(await help.locator('section:first-child strong').allTextContents(), ['4 темы', '4 темы'])
  for (const width of [1200, 981, 820, 375, 320]) {
    await page.setViewportSize({ width, height: 720 })
    const guide = await help.locator('.topic-guide').boundingBox()
    const next = await help.locator('.next-rounds').boundingBox()
    assert.ok(next.y > guide.y + guide.height && Math.abs(next.width - guide.width) < 1)
    const header = page.locator('.pool-heading')
    const bounds = await header.boundingBox()
    const count = await header.locator('.favorite-count').boundingBox()
    assert.ok(Math.abs(count.x + count.width / 2 - bounds.x - bounds.width / 2) < 1)
    assert.ok(Math.abs(count.y + count.height / 2 - bounds.y - bounds.height / 2) < 1)
    assert.ok(await header.evaluate(el => el.scrollWidth <= el.clientWidth))
    const panel = await page.locator('.topic-panel').boundingBox()
    assert.ok(width > 980 ? guide.x >= panel.x + panel.width : guide.y >= panel.y + panel.height)
    assert.ok(await help.evaluate(el => el.scrollWidth <= el.clientWidth))
  }
  await page.locator('.add-topic').click()
  const saved = page.waitForResponse(r => r.request().method() === 'PATCH' && r.request().postDataJSON().type === 'upsertTopics')
  await page.locator('#topic-field-4').fill('Запасная без вопросов')
  const result = await (await saved).json()
  assert.equal(result.ready, false)
  assert.equal(result.playableCount, 4)
  await page.locator('.wizard-steps button').nth(3).click()
  await page.locator('.wizard-steps button').last().click()
  await page.locator('.export-strip').getByRole('button', { name:'Открыть в игре' }).waitFor()
  await page.locator('.archive-button').click()
  const downloaded = page.waitForEvent('download')
  await button('Скачать ZIP').click()
  const archive = await downloaded
  const response = await page.request.post(url.origin + '/api/v1/rooms', { data: await readFile(await archive.path()) })
  assert.equal(response.status(), 201)
  await button('Готово').click()
  await page.setViewportSize({ width: 1280, height: 850 })
  await button('Игра').click()
  await button('Начать игру →').click()
  await button('Подтвердить и начать →').click()
  await page.getByRole('heading', { name: 'Раунд 1', exact: true }).waitFor()
})

test('Сохранённый черновик открывается в игре без ZIP, этапы связаны с ID операции', { timeout: 20000 }, async t => {
  const { url, cleanup, data } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор', exact: true }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.next-rounds').waitFor()
  assert.equal(await page.getByRole('button', {name:'Открыть в игре', exact:true}).count(), 0)
  await page.locator('.wizard-steps button').nth(3).click()
  await page.locator('.wizard-steps button').last().click()
  const summary = page.locator('.pack-summary .final-description')
  await summary.waitFor()
  assert.ok(await summary.evaluate(el => el.nextElementSibling.getBoundingClientRect().top - el.getBoundingClientRect().bottom >= 12))
  const zipPosts = []
  page.on('request', request => {
    if (request.method() === 'POST' && new URL(request.url()).pathname === '/api/v1/rooms') zipPosts.push(request)
  })
  const [response] = await Promise.all([
    page.waitForResponse(response => response.url().endsWith('/play') && response.request().method() === 'POST'),
    page.getByRole('button', { name: 'Открыть в игре', exact: true }).click(),
  ])
  assert.equal(response.status(), 201)
  const operationId = response.request().headers()['x-selfgame-operation']
  assert.match(operationId, /^[0-9a-f-]{36}$/)
  await page.locator('.host-lobby-roster').waitFor()
  assert.equal(zipPosts.length, 0)
  const entries = (await readFile(join(data, 'server.jsonl'), 'utf8')).trim().split('\n')
    .map(line => JSON.parse(line))
    .filter(record => record.data.operationId === operationId)
  assert.deepEqual(entries.filter(record => record.event === 'operation.stage').map(record => record.data.stage),
    ['accepted', 'reading_draft', 'checking_stored_media', 'building_board', 'saving_lobby', 'lobby_ready'])
  assert.ok(entries.some(record => record.event === 'operation.end' && record.data.status === 201))
})

test('Карточка сохраняет одного отвечающего, режим и вопрос финала настраиваются на втором шаге', async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  page.setDefaultTimeout(6000)
  await page.goto(url.href)
  await page.getByRole('button', { name:'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  const steps = page.locator('.wizard-steps button')
  await steps.nth(3).click()
  await page.locator('.round-selection button').first().click()
  await page.locator('.selection-grid:not(.round-selection) button').first().click()
  await page.locator('.difficulty').last().locator('.steps button').first().click()
  const save = () => page.waitForResponse(r => r.request().method() === 'PATCH' && r.ok()).then(r => r.json())
  assert.equal(await page.locator('.hidden-topics-button').count(), 0)
  const gear = page.getByRole('button', {name:'Настройки вопроса'})
  await gear.click()
  await page.getByLabel('Один отвечающий').check()
  await page.getByRole('dialog').getByRole('button',{name:'Отмена'}).click()
  await gear.click()
  assert.ok(!await page.getByLabel('Один отвечающий').isChecked())
  const dialog = page.getByRole('dialog', {name:'Настройки вопроса'})
  await dialog.getByLabel('Один отвечающий').check()
  await dialog.getByLabel('Особый финальный вопрос').check()
  const saved = save()
  await dialog.getByRole('button', {name:'Сохранить'}).click()
  await dialog.waitFor({state:'hidden'})
  const chosen = (await saved).draft.topics.flatMap(t => t.questions).filter(q => q.specialFinal)
  assert.equal(chosen.length, 1)
  assert.equal(chosen[0].singleAnswer, true)
  await page.locator('.question-path button').first().click()
  await steps.first().click()
  assert.deepEqual(await steps.locator('.step-number').allTextContents(), ['1','2','3','4','5'])
  assert.equal(await page.locator('.final-block').count(),0)
  const reserveNote = page.getByText('В каждой теме нужны ещё 2 сложных вопроса в резерв.', {exact:false})
  assert.equal(await reserveNote.count(), 0)
  await page.locator('.next-rounds').click()
  await reserveNote.waitFor()
  await page.locator('.final-block').waitFor()
  assert.equal(await page.locator('.size-options').count(),0)
  assert.equal(await steps.nth(1).getAttribute('aria-current'),'step')
  const source = name => page.locator('.final-sources').getByRole('button',{name,exact:true})
  assert.equal(await source('Из карточки').getAttribute('aria-pressed'),'true')
  assert.equal(await page.locator('.size-ticket .final-modes').count(),0)
  for (const [name,mode] of [['Блиц','blitz'],['Дуэль','duel'],['3 подсказки','hints']]) {
    const change = save()
    await page.locator('.final-modes').getByRole('button',{name}).click()
    assert.equal((await change).draft.finalConfig.mode, mode)
  }
  const done = page.getByRole('button',{name:'Готово',exact:true})
  await page.locator('.final-edit').click()
  assert.equal(await page.locator('#editor-prompt').inputValue(), chosen[0].prompt)
  for (let i=1;i<=3;i++) {
    await page.locator('.final-sidebar button').nth(i).click()
    await page.locator('.hint-panel textarea').fill('Ключ '+i)
  }
  await done.click()
  await page.locator('.final-block').waitFor()
  assert.equal(await steps.nth(1).getAttribute('aria-current'),'step')
  assert.deepEqual(await page.locator('.final-timeline b').allTextContents(), ['×2,5','×2','×1,5','×1'])
  const classic = save()
  await page.locator('.final-modes button').first().click()
  await classic
  await source('Случайный').click()
  const warning = page.getByRole('dialog', {name:'Выбрать случайный вопрос?'})
  await warning.getByText('Отмена').click()
  assert.equal(await source('Из карточки').getAttribute('aria-pressed'), 'true')
  const cleared = save()
  await source('Случайный').click()
  await warning.getByRole('button', {name:'Выбрать случайный', exact:true}).click()
  const reset = (await cleared).draft
  assert.deepEqual(reset.finalConfig.hints, ['', '', ''])
  assert.ok(reset.topics.every(t => t.questions.every(q => !q.specialFinal)))
  await steps.nth(2).click()
  await page.locator('.topic-gear').first().click()
  await page.getByRole('checkbox', {name:/Первый отвечающий/}).check()
  await page.getByRole('dialog').getByRole('button', {name:'Сохранить'}).click()
  await page.getByRole('dialog').waitFor({state:'hidden'})
  await steps.nth(3).click()
  await page.locator('.round-selection button').first().click()
  await page.locator('.selection-grid:not(.round-selection) button').first().click()
  await gear.click()
  assert.ok(await page.getByLabel('Один отвечающий').isChecked())
  assert.ok(await page.getByLabel('Один отвечающий').isDisabled())
  assert.equal(await page.getByLabel('Особый финальный вопрос').count(),0)
})

test('Отдельные финалы пака и тем не заменяют обычные вопросы', async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage()
  const errors=[]
  page.on('pageerror',e=>errors.push(e.message))
  page.setDefaultTimeout(6000)
  await page.goto(url.href)
  await page.getByRole('button', { name:'Конструктор' }).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  const steps = page.locator('.wizard-steps button')
  await steps.nth(1).click()
  await page.locator('.final-modes').getByText('3 подсказки').click()
  const done = page.getByRole('button',{name:'Готово',exact:true})
  const enterFinal = page.locator('.final-edit')
  const tab = i => page.locator('.final-sidebar button').nth(i)
  async function fillCard(text) {
    await page.locator('#editor-prompt').fill(text)
    await page.locator('#editor-answer').fill('Стамбул')
    for(let i=1;i<=3;i++){
      await tab(i).click()
      await page.locator('.hint-panel textarea').fill(text+' '+i)
    }
    await done.click()
    await page.locator('.final-sidebar').waitFor({state:'hidden'})
  }
  await enterFinal.click()
  await fillCard('Финал пака')
  await enterFinal.click()
  assert.equal(await page.locator('#editor-prompt').inputValue(),'Финал пака')
  await tab(3).click()
  assert.equal(await page.locator('.hint-panel textarea').inputValue(),'Финал пака 3')
  await done.click()
  const random = page.locator('.final-sources').getByText('Случайный')
  const modal = page.getByRole('dialog', {name:'Перейти к классическому финалу?'})
  await random.click()
  await modal.getByText('Отмена').click()
  const hints = page.locator('.final-modes').getByText('3 подсказки')
  assert.equal(await hints.getAttribute('aria-pressed'), 'true')
  await random.click()
  await modal.getByRole('button', {name:'Перейти к классическому', exact:true}).click()
  await page.locator('.final-sources [aria-pressed=true]').filter({hasText:'Случайный'}).waitFor()
  assert.equal(await page.locator('.final-modes').getByText('Классический').getAttribute('aria-pressed'), 'true')
  await hints.click()
  await enterFinal.click()
  await tab(3).click()
  assert.equal(await page.locator('.hint-panel textarea').inputValue(),'Финал пака 3')
  await done.click()
  await page.locator('.final-sources').getByText('По темам').click()
  await steps.nth(3).click()
  await page.locator('.round-selection button').first().click()
  const themes = page.locator('.selection-grid:not(.round-selection) button')
  for(let i=0;i<2;i++) {
    await themes.nth(i).click()
    const prompt = await page.locator('#editor-prompt').inputValue()
    await page.locator('.topic-final-open').click()
    assert.equal(await page.locator('#editor-prompt').inputValue(),'')
    await fillCard('Финал темы '+i)
    const colors = button => {
      const style = getComputedStyle(button)
      return [style.backgroundColor, style.borderColor, style.color]
    }
    const finalButton = page.locator('.topic-final-open')
    const readyColors = await page.locator('.difficulty button.done:not(.current)').first().evaluate(colors)
    assert.deepEqual(await finalButton.evaluate(colors), readyColors)
    if (i === 0) {
      await finalButton.click()
      await tab(3).click()
      await page.locator('.hint-panel textarea').fill('')
      await done.click()
      assert.notDeepEqual(await finalButton.evaluate(colors), readyColors)
      await finalButton.click()
      await tab(3).click()
      await page.locator('.hint-panel textarea').fill('Третья подсказка')
      await done.click()
      assert.deepEqual(await finalButton.evaluate(colors), readyColors)
    }
    assert.equal(await page.locator('#editor-prompt').inputValue(),prompt)
    await page.locator('.topic-final-open').click()
    assert.equal(await page.locator('#editor-prompt').inputValue(),'Финал темы '+i)
    await tab(1).click()
    assert.equal(await page.locator('.hint-panel textarea').inputValue(),'Финал темы '+i+' 1')
    await done.click()
    await page.locator('.question-path button').nth(1).click()
  }
  await steps.nth(1).click()
  await page.getByText(/Готово финальных карточек · 2 из/).waitFor()
  await page.locator('.final-sources').getByText('Один на пак').click()
  await enterFinal.click()
  assert.equal(await page.locator('#editor-prompt').inputValue(),'Финал пака')
  assert.deepEqual(errors,[])
})

test('На телефоне финал можно заполнить до создания тем и вернуться к раундам', async t => {
  const {url, cleanup} = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({viewport:{width:320,height:650}})
  page.setDefaultTimeout(5000)
  const errors = []
  page.on('pageerror', error => errors.push(error.message))
  await page.goto(url.href)
  await page.getByRole('button',{name:'Конструктор'}).click()
  await page.locator('.route-create').click()
  await page.getByPlaceholder('Вечер викторин').fill('Тестовый пак')
  await page.locator('.next-rounds').click()
  await page.locator('.final-sources').getByText('Один на пак').click()
  const edit = page.locator('.final-edit')
  await edit.click()
  await page.locator('#editor-prompt').fill('Столица Италии?')
  await page.locator('#editor-answer').fill('Рим')
  await page.getByRole('button',{name:'Готово',exact:true}).click()
  const back = page.locator('.builder-head').getByRole('button',{name:'Назад',exact:true})
  await page.locator('.final-block').getByText('Столица Италии?').waitFor()
  await page.locator('.next-final').click()
  await page.locator('.topic-step').waitFor()
  await back.click()
  await page.locator('.final-block').waitFor()
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
  await back.click()
  await page.locator('.next-rounds').click()
  await edit.click()
  assert.equal(await page.locator('#editor-answer').inputValue(), 'Рим')
  assert.deepEqual(errors, [])
})

test('Финал не пересохраняет текущий режим и показывает обе версии подсказок при конфликте', async t => {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage({ reducedMotion: 'reduce' })
  page.setDefaultTimeout(5000)
  await page.goto(url.href)
  await page.getByRole('button', { name: 'Конструктор' }).click()
  await page.locator('.route-create').click()
  await page.getByPlaceholder('Вечер викторин').fill('Тестовый пак')
  await page.locator('.next-rounds').click()
  const hints = page.locator('.final-modes').getByText('3 подсказки')
  await hints.click()
  await page.locator('.final-edit').click()
  await page.locator('#editor-prompt').fill('Столица Италии?')
  await page.locator('#editor-answer').fill('Рим')
  const firstHint = page.locator('.final-sidebar button').nth(1)
  await firstHint.click()
  const text = page.locator('.hint-panel textarea')
  await text.fill('Вечный город')
  const done = page.getByRole('button', { name: 'Готово', exact: true })
  await done.click()
  await page.locator('.final-block').waitFor()
  const writes = []
  await page.route('**/api/v1/drafts/*', route => {
    if (route.request().method() !== 'PATCH') return route.continue()
    writes.push(route.request().postDataJSON().type)
    return route.fulfill({ status: 409, json: { error: { code: 'REVISION_CONFLICT' } } })
  })
  await hints.click()
  await page.locator('.final-sources').getByText('Один на пак').click()
  await page.locator('.final-edit').click()
  await firstHint.click()
  await text.fill('На семи холмах')
  await done.click()
  await page.getByRole('button', { name: 'Сравнить версии' }).click()
  const versions = page.locator('.review-columns section')
  await versions.first().getByText('На семи холмах').waitFor()
  await versions.last().getByText('Вечный город').waitFor()
  await versions.last().getByText('Столица Италии?').waitFor()
  await page.getByRole('button', { name: 'Открыть версию сервера' }).click()
  assert.equal(await text.inputValue(), 'Вечный город')
  assert.deepEqual(writes, ['upsertQuestion'])
  await done.click()
  await page.locator('.builder-archive-tools .archive-button').click()
  await page.locator('.archive-cover .sub').getByText(/1 вопрос$/).waitFor()
})

test('Зависшую загрузку вложения можно прервать и повторить без нового выбора файла', async t => {
  const { page, prompt, uploads, errors } = await mediaEditor(t)
  let resume
  const held = new Promise(resolve => { resume = resolve })
  await page.route('**/drafts/*/assets', async route => {
    await held
    await route.abort()
  }, { times: 1 })
  await prompt.locator('[data-media-side] .attach-media').click()
  const dialog = page.locator('.builder-media-dialog')
  await dialog.locator('input[type=file]').setInputFiles({
    name: 'фото.avif', mimeType: 'image/avif',
    buffer: await readFile(new URL('./fixtures/photo.avif', import.meta.url)),
  })
  const save = dialog.getByRole('button', { name: 'Сохранить' })
  try {
    await save.click()
    await dialog.getByRole('button', { name: 'Прервать загрузку' }).click()
    await save.waitFor()
    assert.equal(await prompt.locator('.attachment-tile').count(), 0)
  } finally {
    resume()
  }
  await save.click()
  await dialog.waitFor({state: 'hidden'})
  assert.equal(await prompt.locator('.attachment-meta small').innerText(), 'Изображение · AVIF')
  assert.equal(uploads.length, 2)
  assert.deepEqual(errors, [])
})

async function openFirstTopic(t, options) {
  const { url, cleanup } = await startServer(t)
  const browser = await chromium.launch()
  cleanup.push(() => browser.close())
  const page = await browser.newPage(options)
  page.setDefaultTimeout(5000)
  await page.goto(url.href)
  await page.getByRole('button', {name:'Конструктор'}).click()
  await page.locator('.builder input[type=file]').setInputFiles(fileURLToPath(pack))
  await page.locator('.wizard-steps button').nth(3).click()
  await page.locator('.round-selection button').first().click()
  await page.locator('.selection-grid:not(.round-selection) button').first().click()
  await page.locator('.topic-final-open').waitFor()
  return page
}

test('Вложенный финал сохраняет шаг, позицию панели и исходную карточку', async t => {
  const page = await openFirstTopic(t, {viewport:{width:1200,height:1000}, reducedMotion:'no-preference'})
  const steps = page.locator('.wizard-steps button')
  const panel = page.locator('.wizard-steps')
  const prompt = page.locator('#editor-prompt')
  const path = page.locator('.question-path')
  await page.locator('.difficulty .steps button.done').nth(1).click()
  const original = await prompt.inputValue()
  const topic = await page.locator('.question-layout h2').first().innerText()
  await page.evaluate(() => {
    const animate = Element.prototype.animate
    window.paneOffsets = []
    Element.prototype.animate = function (frames, options) {
      if (options?.id === 'final-pane' && this.matches('section')) {
        window.paneOffsets.push(parseFloat(frames[0].translate))
      }
      return animate.call(this, frames, options)
    }
  })
  const box = await panel.boundingBox()
  await page.locator('.topic-final-open').click()
  assert.deepEqual(await panel.boundingBox(), box)
  assert.equal(await steps.nth(3).getAttribute('aria-current'), 'step')
  assert.deepEqual(await path.locator('button').allTextContents(), [topic,'Финал'])
  await prompt.fill('Вопрос темы')
  await page.locator('.final-sidebar button').nth(2).click()
  assert.match(await path.innerText(), /Подсказка 2/)
  await page.locator('.hint-panel textarea').fill('Факт')
  await steps.nth(3).click()
  await page.locator('.topic-final-open').waitFor()
  assert.equal(await prompt.inputValue(), original)
  const offsets = await page.evaluate(() => window.paneOffsets)
  assert.ok(offsets[0] > 0 && offsets.at(-1) < 0)
  await page.locator('.topic-final-open').click()
  assert.equal(await prompt.inputValue(), 'Вопрос темы')
  await page.locator('.final-sidebar button').nth(2).click()
  assert.equal(await page.locator('.hint-panel textarea').inputValue(), 'Факт')
  await steps.nth(1).click()
  await page.locator('.final-sources').getByText('Один на пак').click()
  await page.emulateMedia({reducedMotion:'reduce'})
  const motionCount = await page.evaluate(() => window.paneOffsets.length)
  const finalBox = await panel.boundingBox()
  await page.locator('.final-edit').click()
  assert.equal(await steps.nth(1).getAttribute('aria-current'), 'step')
  assert.deepEqual(await panel.boundingBox(), finalBox)
  assert.equal(await page.evaluate(() => window.paneOffsets.length), motionCount)
  await prompt.fill('Общий вопрос')
  await steps.nth(1).click()
  await page.locator('.final-block').getByText('Общий вопрос').waitFor()
  await page.locator('.final-edit').click()
  await steps.nth(3).click()
  await page.locator('.round-selection').waitFor()
  assert.equal(await steps.nth(3).getAttribute('aria-current'), 'step')
})

test('Двойной выход из финала темы возвращает к карточке без потери прокрутки', async t => {
  const page = await openFirstTopic(t, {viewport:{width:1200,height:550}, reducedMotion:'no-preference'})
  const open = page.locator('.topic-final-open')
  const bottom = await page.evaluate(() => {
    window.scrollTo(0, document.body.scrollHeight)
    return scrollY
  })
  assert.ok(bottom > 0)
  await open.click()
  await page.waitForFunction(() => scrollY === 0)
  await page.locator('.final-sidebar button').nth(1).click()
  await page.locator('.hint-panel textarea').fill('Подсказка')
  await page.evaluate(() => {
    document.querySelector('.builder-head button').click()
    document.querySelector('.question-path button').click()
  })
  await open.waitFor()
  await page.evaluate(() => Promise.allSettled(document.getAnimations().filter(a => a.id === 'final-pane').map(a => a.finished)))
  assert.equal(await page.evaluate(() => scrollY), bottom)
  assert.match(await page.locator('.wizard-steps .current').innerText(), /Вопросы/)
})

test('Готовность особого вопроса викторины учитывает количество и уникальность вариантов', async t => {
  const page = await openFirstTopic(t, {reducedMotion:'reduce'})
  const steps = page.locator('.wizard-steps button')
  await page.locator('.difficulty').last().locator('.steps button').first().click()
  await page.locator('.question-gear').click()
  await page.getByLabel('Особый финальный вопрос').check()
  const save = page.getByRole('dialog').getByRole('button', {name:'Сохранить'})
  await save.click()
  await steps.nth(2).click()
  await page.locator('.topic-gear').first().click()
  await page.locator('#topic-quiz').check()
  await page.locator('.quiz-count').fill('2')
  await save.click()
  await steps.nth(1).click()
  await page.getByText('Проверьте варианты ответа').waitFor()
  await page.locator('.final-edit').click()
  const tick = page.locator('.final-sidebar button').first().locator('.ui-icon')
  assert.equal(await tick.count(), 0)
  await page.locator('.quiz-add').click()
  const inputs = page.locator('.quiz-option input[type=text]')
  await inputs.nth(1).fill(await inputs.first().inputValue())
  assert.equal(await tick.count(), 0)
  await inputs.nth(1).fill('Другой вариант')
  await tick.waitFor()
  await page.getByRole('button', {name:'Готово',exact:true}).click()
  await page.locator('.final-label .good').getByText('Вопрос готов').waitFor()
})

test('После удаления исходной карточки другим автором финал возвращает к соседней', async t => {
  const page = await openFirstTopic(t, {reducedMotion:'reduce'})
  const last = page.locator('.difficulty').last()
  const count = await last.locator('button').count()
  const added = page.waitForResponse(r => r.request().method() === 'PATCH' && r.request().postDataJSON().type === 'upsertQuestion')
  await last.locator('.add-question').click()
  const response = await added
  const {revision} = await response.json()
  const {questionId} = response.request().postDataJSON().payload
  await page.locator('.topic-final-open').click()
  const removed = await page.request.patch(response.url(), {
    headers: response.request().headers(),
    data: {type:'removeQuestion', operationId:crypto.randomUUID(), baseRevision:revision, payload:{questionId, confirm:true}},
  })
  assert.equal(removed.status(), 200, await removed.text())
  await page.locator('#editor-prompt').fill('Изменение в финале')
  await page.getByRole('button', {name:'Готово',exact:true}).click()
  await page.getByRole('button', {name:'Сравнить версии'}).click()
  await page.getByRole('button', {name:'Открыть версию сервера'}).click()
  await page.getByRole('button', {name:'Готово',exact:true}).click()
  await page.locator('.topic-final-open').waitFor()
  assert.equal(await last.locator('button').count(), count)
  assert.equal(await last.locator('button.current').count(), 1)
})

test('Проверка скрывает запуск, если не хватает обязательных вопросов', async t => {
  const page = await openFirstTopic(t, {reducedMotion:'reduce'})
  await page.locator('#editor-prompt').fill('')
  const steps = page.locator('.wizard-steps button')
  await steps.nth(3).click()
  await steps.last().click()
  await page.locator('.export-strip').getByText('Черновик', {exact:true}).waitFor()
  assert.equal(await page.getByRole('button', {name:'Открыть в игре', exact:true}).count(), 0)
})
