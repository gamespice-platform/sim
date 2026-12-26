const pw = require('playwright');
const url = process.argv[2];
(async () => {
  for (const [engine, device, q] of [['webkit','iPhone 15','']]) {
    const tag = engine + '/' + device + q;
    let b;
    try {
      b = await pw[engine].launch(engine === 'chromium' ? {args:['--use-angle=swiftshader','--enable-unsafe-swiftshader','--ignore-gpu-blocklist']} : {});
      const ctx = await b.newContext({...pw.devices[device]});
      const page = await ctx.newPage();
      const lines = [], wasm = [];
      page.on('console', m => lines.push(m.text()));
      page.on('pageerror', e => lines.push('PAGEERROR ' + e.message));
      page.on('response', r => { if (/\.wasm(\?|$)/.test(r.url())) wasm.push(r.status() + ' ' + r.url().split('/').pop()); });
      await page.goto(url + q, {timeout: 60000});
      await page.waitForTimeout(60000);
      const st = await page.evaluate(() => ({natives: window.__TMC_NATIVES__, isolated: self.crossOriginIsolated, url: location.search}));
      console.log('=== ' + tag, JSON.stringify(st));
      console.log('wasm:', wasm.join(', '));
      for (const l of lines.filter(l => /gs-sim|gdext|godot-rust|Godot Engine|error|fail|side module|WebGL/i.test(l)).slice(0, 14)) console.log('  ' + l.slice(0, 220));
    } catch (e) { console.log('=== ' + tag + ' FAILED ' + e.message.split('\n').slice(0,6).join(' | ')); }
    if (b) await b.close();
  }
})();
