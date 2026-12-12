// Logs in to the admin UI and screenshots the dashboard, API keys and request logs pages.
// The spend page is left out: /spend/analytics is not yet fed by the request pipeline,
// so it renders empty (see the Roadmap in README.md).
// Usage: node ui.cjs <ui-url> <out-dir> <email> <password>
// Needs the `playwright` package on NODE_PATH and a Chromium it can launch
// (PLAYWRIGHT_CHROMIUM overrides the executable).
const { chromium } = require('playwright')

const [url, outDir, email, password] = process.argv.slice(2)
// [file, path, clip height]: the dashboard is cut below its metric cards, because its
// charts read the same not-yet-populated spend analytics.
const pages = [
  ['ui-dashboard.png', '/', 450],
  ['ui-keys.png', '/api-keys', 0],
  ['ui-logs.png', '/logs', 0],
]

;(async () => {
  const browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM || undefined })
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 })
  await page.goto(`${url}/login`)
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
  await browser.close()
})().catch((err) => {
  console.error(err)
  process.exit(1)
})
