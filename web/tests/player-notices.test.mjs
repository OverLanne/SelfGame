import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { chromium } from 'playwright-core'

const build = new URL('../dist/', import.meta.url)
const origin = 'http://localhost'
const name = 'А'.repeat(24)

async function openPlayer(browser, game, onReady) {
  const page = await browser.newPage({ viewport: { width: 390, height: 665 }, isMobile: true, hasTouch: true, reducedMotion: 'reduce' })
  page.setDefaultTimeout(3000)
  const snapshot = {
    roomId: 'abcd', role: 'player', revision: 1, playerId: 'one', game, packName: 'Тест',
    players: [{ id: 'one', name: 'Игрок', connected: true, seat: 0 }, { id: 'two', name, connected: true, seat: 1 }],
  }
  await page.route(origin + '/**', async route => {
    const path = new URL(route.request().url()).pathname
    if (path === '/api/v1/rooms/abcd/state') return game ? route.fulfill({ json: snapshot }) :
      route.fulfill({ status: 404, json: { error: { code: 'ROOM_NOT_FOUND' } } })
    const asset = path === '/join/abcd' ? 'index.html' : path.slice(1)
    const body = await readFile(new URL(asset, build))
    return route.fulfill({ body, contentType: asset.endsWith('.js') ? 'text/javascript' :
      asset.endsWith('.css') ? 'text/css' : asset.endsWith('.html') ? 'text/html' : 'image/png' })
  })
  // Navigation can finish before the player opens the live connection.
  const connected = Promise.withResolvers()
  await page.routeWebSocket('**/live?*', socket => {
    const send = next => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: next }))
    send(snapshot)
    onReady?.(game => send({ ...snapshot, revision: ++snapshot.revision, game }))
    connected.resolve()
  })
  await page.goto(origin + '/join/abcd')
  if (onReady) {
    const timeout = setTimeout(() => connected.reject(new Error('Игрок не подключился к WebSocket')), 3000)
    try { await connected.promise } finally { clearTimeout(timeout) }
  }
  return page
}

test('Уведомления игрока на телефоне не растягиваются на весь экран и не обрезают имена', { timeout: 20000 }, async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  for (const extra of [
    null,
    { riskFree: { recipient: 'one', nominal: 200 } },
    { riskFree: { recipient: 'two', nominal: 3500 } },
    { auctionResult: { winner: 'two', points: 100000 } },
  ]) {
    const page = await openPlayer(browser, extra && {
      phase: 'reading', phaseId: 'first', remainingMs: 15000,
      settings: { buzz: 15, answer: 10, read: 8 }, scores: { one: 0, two: 0 }, round: 1, rounds: 1,
      question: { prompt: 'Пример', points: 100, topic: 'Тема' }, participants: ['one', 'two'], ...extra,
    })
    const toast = page.locator(extra ? '.toast-region-top .speaker-toast' : '.ui-toast')
    await toast.waitFor()
    if (!extra) assert.match(await toast.innerText(), /Комната недоступна/)
    for (const width of [390, 320]) {
      await page.setViewportSize({ width, height: 665 })
      const box = await toast.boundingBox()
      assert.ok(box.height <= 110 && box.x >= 10 && box.x + box.width <= width - 10)
      assert.ok(extra ? box.y < 20 : box.y + box.height >= 645)
      assert.ok(await toast.evaluate(el => [el.parentElement, el, ...el.querySelectorAll('p, strong, small, b')]
        .every(node => node.scrollWidth <= node.clientWidth + 1 && node.scrollHeight <= node.clientHeight + 1)))
    }
    if (!extra) {
      await toast.getByRole('button', { name: 'Закрыть сообщение' }).click()
      await toast.waitFor({ state: 'hidden' })
    }
    await page.close()
  }
})

test('Персональный лимит и черновики финала на телефоне при паузе, подсказке и смене вопроса', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const participants = ['one', 'two']
  const base = { settings: { buzz: 15, answer: 10, read: 8 }, scores: { one: -800 }, participants, round: 1, rounds: 1, remainingMs: 15000 }
  const auction = { ...base, phase: 'auction', phaseId: 'a', event: { topic: 'Тема', points: 300, canBid: true, bidLimit: 100 } }
  let show
  const page = await openPlayer(browser, auction, send => { show = send })
  await page.setViewportSize({ width: 320, height: 568 })
  const bid = page.getByLabel('Ваша ставка')
  const place = page.getByRole('button', { name: 'Поставить' })
  await bid.fill('101')
  assert.ok(await place.isDisabled())
  await bid.fill('100')
  assert.ok(await place.isEnabled())
  show({ ...auction, event: { ...auction.event, top: ['two', 100] } })
  await page.getByText('Предел достигнут').waitFor()
  const final = { stage:'bets', mode:'hints', themes:['Тема'], participants, betReady:[], answerReady:[] }
  const bets = { ...base, phase:'final', phaseId:'bets', finalRound:final }
  show(bets)
  const confirm = page.getByRole('button', { name:'Подтвердить ставку' })
  await bid.fill('101')
  assert.ok(await confirm.isDisabled())
  await bid.fill('100')
  assert.ok(await confirm.isEnabled())
  async function pause(game) {
    show({ ...game, paused: true })
    await page.locator('.player-pause-card').waitFor()
    show(game)
    await page.locator('.final-scene').waitFor()
  }
  await pause(bets)
  assert.equal(await bid.inputValue(), '100')
  const answers = { ...bets, phaseId:'answers', finalRound: { ...final, stage:'answers', prompt:'Вопрос', hints:[], step:0 } }
  show(answers)
  const answer = page.getByLabel('Ваш ответ')
  await answer.fill('Стамбул')
  const hints = { ...answers, finalRound:{ ...answers.finalRound, step:3, hints:['А'.repeat(300),'Б','В'] } }
  show(hints)
  await page.getByText('Подсказка 3 из 3', { exact:false }).waitFor()
  await pause(hints)
  assert.equal(await answer.inputValue(), 'Стамбул')
  const fits = () => page.locator('.final-scene').evaluate(el => el.scrollWidth <= el.clientWidth + 1)
  assert.ok(await fits())
  const blitz = { ...bets, phaseId:'blitz', finalRound: { ...final, mode:'blitz', blitzThemes: ['А','Б','В'] } }
  show(blitz)
  await page.getByRole('button', { name: 'Разделить лимит поровну' }).click()
  await pause(blitz)
  await page.getByText('Распределено 100 из 100').waitFor()
  await page.getByLabel('Вопрос 1').fill('35')
  assert.ok(await confirm.isDisabled())
  assert.ok(await fits())
  show({ ...answers, phaseId:'blitz2', finalRound: { ...answers.finalRound, mode:'blitz', step:1 } })
  assert.equal(await answer.inputValue(), '')
  show({ ...answers, phaseId:'duel', finalRound: { ...answers.finalRound, mode:'duel', duel:{ eligible:participants, queue:['two'], rejected:0, open:true } } })
  await page.getByRole('button', { name:'Ответить' }).waitFor()
  assert.ok(await fits())
})

test('Замена вопроса с тем же файлом открывает новый фрагмент у игрока', async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const game = {
    phase:'reading', phaseId:'first', remainingMs:null,
    settings:{ buzz:15, answer:10, read:8 }, scores:{one:0,two:0}, round:1, rounds:1,
    participants:['one','two'],
    question:{ prompt:'Первый фрагмент', points:100, topic:'Кино' },
  }
  let show
  const page = await openPlayer(browser, game, send => { show = send })
  const body = await readFile(new URL('./fixtures/portrait.webm', import.meta.url))
  await page.route('**/media/**', route => {
    const offset = Number(route.request().headers().range?.match(/bytes=(\d+)-/)?.[1] || 0)
    return route.fulfill({ status:206, contentType:'video/webm', body:body.subarray(offset),
      headers:{'accept-ranges':'bytes','content-range':'bytes '+offset+'-'+(body.length-1)+'/'+body.length} })
  })
  const first = { ...game.question, promptPhoto:'movie', promptMime:'video/webm', promptStartMs:0 }
  show({ ...game, question:first })
  const video = page.locator('.player-question-media video')
  const original = await video.elementHandle()
  await page.waitForFunction(node => node.readyState > 0, original)
  const startMs = await original.evaluate(el => Math.floor(el.duration * 500))
  assert.ok(startMs > 0)
  show({ ...game, phaseId:'second', question:{ ...first, prompt:'Второй фрагмент', promptStartMs:startMs } })
  await page.getByText('Второй фрагмент').waitFor()
  assert.equal(await original.evaluate(el => el.isConnected),false)
  await page.waitForFunction(ms => {
    const el = document.querySelector('.player-question-media video')
    return el.readyState > 0 && Math.abs(el.currentTime * 1000 - ms) < 10
  }, startMs)
})
