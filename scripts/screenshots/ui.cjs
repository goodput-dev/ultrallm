// Screenshots the login page, logs in to the admin UI and screenshots each page below,
// then sends one message from the playground through the gateway and screenshots it.
// Usage: node ui.cjs <ui-url> <out-dir> <email> <password>
// Needs the `playwright` package on NODE_PATH and a Chromium it can launch
// (PLAYWRIGHT_CHROMIUM overrides the executable).
const { chromium } = require('playwright')

const [url, outDir, email, password] = process.argv.slice(2)
// [file, path, clip height]; 0 captures the whole viewport. The dashboard is cut below
// its metric cards, because its charts read the /spend/* analytics, which the request
// pipeline does not feed yet (#6), and its Recent Activity list is sample data. For the
// same reason the Spend Analytics page is left out, and so is Models, which calls an
// endpoint the gateway lacks (#8).
const pages = [
  ['ui-dashboard.png', '/', 450],
  ['ui-users.png', '/users', 0],
  ['ui-keys.png', '/api-keys', 0],
  ['ui-logs.png', '/logs', 0],
  ['ui-health.png', '/health', 470], // the status cards; its model panel calls a missing endpoint
  ['ui-webhooks.png', '/webhooks', 0],
]

;(async () => {
  const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM || undefined })
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 })
  await page.goto(`${url}/login`)
  await page.waitForLoadState('networkidle')
  await page.screenshot({ path: `${outDir}/ui-login.png` })
  console.log(`${outDir}/ui-login.png`)
  await page.fill('input[type=email]', email)
  await page.fill('input[type=password]', password)
  await page.click('button[type=submit]')
  await page.waitForURL((u) => !u.pathname.startsWith('/login'), { timeout: 15000 })
  for (const [file, path, clipHeight] of pages) {
    await page.goto(`${url}${path}`)
    await page.waitForLoadState('networkidle')
    await page.waitForTimeout(1500) // let charts finish animating
    const clip = clipHeight ? { x: 0, y: 0, width: 1440, height: clipHeight } : undefined
    await page.screenshot({ path: `${outDir}/${file}`, clip })
    console.log(`${outDir}/${file}`)
  }
  // Playground: pick a configured model, send a message, wait for the streamed reply.
  await page.goto(`${url}/playground`)
  await page.waitForLoadState('networkidle')
  await page.locator('button[id^="headlessui-listbox-button"]').first().click()
  await page.getByRole('option', { name: /GPT-4o Mini/ }).click()
  await page.fill('input[placeholder="Type your message..."]', 'Write a one-line status update for the search team')
  await page.click('form button[type=submit]')
  await page.waitForFunction(() => !document.querySelector('.animate-bounce'), null, { timeout: 15000 })
  await page.waitForTimeout(1000)
  await page.screenshot({ path: `${outDir}/ui-playground.png` })
  console.log(`${outDir}/ui-playground.png`)
  await browser.close()
})().catch((err) => {
  console.error(err)
  process.exit(1)
})
