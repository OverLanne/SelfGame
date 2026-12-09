import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { chromium, devices } from 'playwright-core'

async function serveAsset(route, asset) {
  const body = await readFile(new URL('../dist' + asset, import.meta.url))
  return route.fulfill({ body, contentType: asset.endsWith('.js') ? 'text/javascript' :
    asset.endsWith('.css') ? 'text/css' : asset.endsWith('.html') ? 'text/html' : 'image/png' })
}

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
