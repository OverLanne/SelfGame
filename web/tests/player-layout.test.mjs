import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { chromium, devices } from 'playwright-core'

async function serveAsset(route, asset) {
  const body = await readFile(new URL('../dist' + asset, import.meta.url))
  return route.fulfill({ body, contentType: asset.endsWith('.js') ? 'text/javascript' :
    asset.endsWith('.css') ? 'text/css' : asset.endsWith('.html') ? 'text/html' : 'image/png' })
}

test('Приглашение на низком экране доступно целиком и переносит длинное название пака', { timeout: 15000 }, async t => {
  const browser = await chromium.launch()
  t.after(() => browser.close())
  const page = await browser.newPage({
    ...devices['iPhone 13'], viewport: { width: 320, height: 320 }, reducedMotion: 'reduce',
  })
  const packName = 'ДлинноеНазваниеПака'.repeat(5)
  await page.route('http://localhost/**', route => {
    const { pathname } = new URL(route.request().url())
    if (pathname.endsWith('/state')) return route.fulfill({ status: 401 })
    if (pathname.endsWith('/invitation')) return route.fulfill({
      json: { packName, hostName: 'Ведущий', acceptingPlayers: true, playerCount: 0, playerLimit: 10 },
    })
    return serveAsset(route, pathname === '/join/abcd' ? '/index.html' : pathname)
  })
  await page.goto('http://localhost/join/abcd')
  const title = page.getByRole('heading', { name: packName })
  await title.waitFor()
  const ticket = await page.locator('.invitation-ticket').boundingBox()
  const main = await page.locator('main').boundingBox()
  assert.ok(ticket.y >= main.y)
  assert.ok(ticket.height > main.height)
  const titleBox = await title.boundingBox()
  assert.ok(titleBox.x + titleBox.width <= ticket.x + ticket.width)
  const form = await page.locator('.player-join-form').boundingBox()
  const ticketTop = await page.locator('.ticket-top').boundingBox()
  assert.notEqual(form.height, ticketTop.height)
  const join = page.getByRole('button', { name: 'Войти в лобби' })
  await join.scrollIntoViewIfNeeded()
  const button = await join.boundingBox()
  assert.ok(button.y >= main.y && button.y + button.height <= main.y + main.height)
})

for (const viewport of [{ width: 320, height: 568 }, { width: 390, height: 664 }, { width: 1280, height: 800 }]) {
  test('Личный счёт, зазор над карточкой и заголовок поля, ширина ' + viewport.width, { timeout: 15000 }, async t => {
    const browser = await chromium.launch()
    t.after(() => browser.close())
    const page = await browser.newPage(viewport.width >= 1000 ? { viewport } : { ...devices['iPhone 13'], viewport, deviceScaleFactor: 1 })
    page.setDefaultTimeout(4500)
    const players = Array.from({ length: 8 }, (_, seat) => ({
      id: String(seat), name: 'Игрок ' + seat, connected: true, seat,
    }))
    const game = {
      settings: { buzz: 15, answer: 10, read: 8 }, round: 1, rounds: 2,
      participants: players.map(p => p.id), scores: Object.fromEntries(players.map(p => [p.id, 0])),
    }
    const snapshot = {
      roomId: 'abcd', role: 'player', revision: 1, playerId: '0', packName: 'Пак', players,
      game: {
        ...game, phase: 'buzz', phaseId: 'first', remainingMs: 15000, canBuzz: true,
        question: { prompt: 'Какой фрукт разминают для гуакамоле, а в кафе кладут на тост с яйцом пашот?', points: 100, topic: 'Тема' },
      },
    }
    await page.route('http://localhost/**', route => {
      const path = new URL(route.request().url()).pathname
      if (path === '/api/v1/rooms/abcd/state') return route.fulfill({ json: snapshot })
      return serveAsset(route, path === '/join/abcd' ? '/index.html' : path)
    })
    let send
    await page.routeWebSocket('**/live?*', socket => {
      send = () => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: snapshot }))
      send()
    })
    await page.goto('http://localhost/join/abcd')
    const buzzer = page.locator('.player-signal-button:enabled')
    await buzzer.waitFor()
    // Measure resting geometry before testing the live transition back to the board.
    await page.evaluate(() => {
      for (const a of document.getAnimations()) {
        if (Number.isFinite(a.effect.getComputedTiming().endTime)) a.finish()
      }
    })
    const noRoster = async () => assert.equal(await page.locator('.player-question-roster, .game-roster, .player-roster-disclosure, summary').count(), 0)
    await noRoster()
    const rect = await page.locator('.player-round-meta').boundingBox()
    const dockRect = await page.locator('.player-question-dock').boundingBox()
    const card = await page.locator('.player-question-body').boundingBox()
    assert.equal(rect.width, card.width)
    assert.ok(card.y - rect.y - rect.height >= 32)
    assert.ok(dockRect.y + dockRect.height <= viewport.height)
    if (process.env.SG_CAPTURE && viewport.width === 390) await page.screenshot({ path: 'test-results/board/question.png' })

    snapshot.revision++
    snapshot.game = {
      ...game, phase: 'field', phaseId: 'second', remainingMs: null, canChoose: true, chooser: '0',
      rows: Array.from({ length: 4 }, (_, i) => ({
        name: 'Тема ' + i, cells: Array.from({ length: 5 }, (_, j) => ({ points: (j + 1) * 100, used: false })),
      })), roundQuestions: 20, roundTopics: 4,
    }
    send()
    const head = page.locator('.player-field-head')
    await head.waitFor()
    const grouped = await head.evaluate(el => el.getAnimations({ subtree: true }).map(a => a.effect.target === el))
    assert.deepEqual(grouped, [true])
    await head.evaluate(el => Promise.all(el.getAnimations().map(a => a.finished)))
    await page.locator('.deck-flight').waitFor({ state: 'detached' })
    assert.equal(await head.evaluate(el => getComputedStyle(el).opacity), '1')
    await noRoster()
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
    snapshot.revision++
    snapshot.game = { ...game, phase: 'roundSummary', phaseId: 'third', roundChanges: { 0: 150, 1: 600 } }
    send()
    await page.locator('.player-summary').getByText('+150').waitFor()
    assert.equal(await page.getByText('Игрок 1').count(), 0)
    await noRoster()
    snapshot.revision++
    snapshot.game = {
      ...game, phase: 'cat', phaseId: 'fourth', chooser: '0', scores: { 0: 150, 1: 9876 },
      event: { canAssign: true, topic: 'Тема', points: 100 },
    }
    send()
    const candidate = page.locator('.player-cat-candidates button').first()
    await candidate.click()
    assert.equal((await candidate.innerText()).trim(), 'Игрок 1')
    assert.ok(await page.getByRole('button', { name: 'Передать вопрос' }).isEnabled())
    await noRoster()
    snapshot.revision++
    snapshot.game = {
      ...game, phase: 'final', phaseId: 'final',
      finalRound: { stage: 'themes', themes: ['Кино', 'Музыка'], turn: '0', participants: game.participants, excluded: [] },
    }
    send()
    await page.locator('.final-stage-card button:enabled').first().waitFor()
    await noRoster()
    snapshot.revision++
    snapshot.game = { ...game, phase: 'lobby', phaseId: 'lobby' }
    send()
    await page.locator('.player-lobby-card').waitFor()
    await noRoster()
  })
}
