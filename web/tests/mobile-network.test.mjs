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
  return { url, cleanup }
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
        await host.getByRole('button', {name:'Показать ответ', exact:true}).click()
        await button(host.getByRole('dialog'), 'Показать всем').click()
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
  await host.locator('.wizard-steps button').nth(1).click()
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
  await host.locator('.wizard-steps button').nth(2).click()
  await host.locator('.selection-grid').waitFor()
  assert.equal(edits.length, 2)
})
