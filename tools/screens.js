// Pictures of every screen, using made-up flights: cargo run --example demo -p watchdog-core > demo.json
// then: node tools/screens.js demo.json <folder> [scale]
const { chromium } = require('playwright');
const fs = require('fs'), path = require('path');
const [, , file, out, scale = '1'] = process.argv;
const demo = JSON.parse(fs.readFileSync(file));

(async () => {
  fs.mkdirSync(out, { recursive: true });
  const browser = await chromium.launch();
  const shoot = async (name, change, act, size = { width: 1080, height: 760 }) => {
    const tab = await browser.newPage({ viewport: size, deviceScaleFactor: +scale, timezoneId: 'Australia/Perth' });
    tab.on('pageerror', (e) => { console.error(name, e); process.exitCode = 1; });
    const d = structuredClone(demo);
    change?.(d.overview);
    await tab.addInitScript((d) => {
      window.__TAURI__ = {
        core: { invoke: async (n, a) => ({ overview: d.overview, status: d.overview.status, flight: d.details[a?.id], granted: false })[n] },
        event: { listen() {} },
      };
    }, d);
    await tab.goto('file://' + path.resolve(__dirname, '../ui/index.html'));
    await tab.waitForTimeout(400);
    await act?.(tab);
    await tab.screenshot({ path: path.join(out, name + '.png') });
    await tab.close();
  };
  const go = (p) => (tab) => tab.click(`[data-page=${p}]`);
  await shoot('flight', null, async (t) => { const c = t.locator('#chart circle[fill="var(--amber)"]').nth(12); const b = await c.boundingBox(); await t.mouse.move(b.x + 4, b.y + 4); });
  await shoot('changes', null, go('changes'));
  await shoot('settings', null, go('settings'));
  await shoot('changes-all', null, go('changes'), { width: 1080, height: 2100 });
  await shoot('first-run', (o) => { o.flights = []; o.batches = []; o.best = null; o.allowed = false; });
  await shoot('small', (o) => { o.status = { state: 'flying', stutters: 3 }; }, null, { width: 720, height: 520 });
  await browser.close();
})();
