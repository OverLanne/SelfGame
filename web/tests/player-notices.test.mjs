import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { chromium } from 'playwright-core'

const build = new URL('../dist/', import.meta.url)
const origin = 'http://localhost'
const name = 'А'.repeat(24)

async function openPlayer(browser, game) {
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
  await page.routeWebSocket('**/live?*', socket => socket.send(JSON.stringify({ v: 1, kind: 'snapshot', payload: snapshot })))
  await page.goto(origin + '/join/abcd')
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
