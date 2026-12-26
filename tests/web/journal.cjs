// Run via quant_web_server/tests/browser.rs against a disposable vault.
// Never use system devices or personal recordings in this test.
const assert = require('node:assert/strict');
const { chromium } = require('playwright');

async function run() {
  const browser = await chromium.launch({
    executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE,
    args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1200, height: 950 } });
    page.setDefaultTimeout(8000);
    const owner = process.env.QUANT_WEB_URL;
    const faults = [];
    page.on('pageerror', error => faults.push(error.name));
    page.on('request', request => {
      if (!(request.url().startsWith('blob:') || new URL(request.url()).origin === owner)) faults.push('external request');
      if (new URL(request.url()).search) faults.push('query string');
    });
    page.on('dialog', dialog => dialog.accept());
    await page.addInitScript(() => {
      window.violations = 0;
      window.streams = [];
      window.addEventListener('securitypolicyviolation', () => window.violations++);
      const devices = navigator.mediaDevices;
      const get = devices.getUserMedia.bind(devices);
      devices.getUserMedia = async options => {
        const stream = await get(options);
        window.streams.push(stream);
        return stream;
      };
    });
    const click = name => page.getByRole('button', { name, exact: true }).click();
    const status = text => page.getByRole('status').filter({ hasText: text }).waitFor();
    const open = async () => {
      await page.getByLabel('Vault passphrase').fill(process.env.QUANT_TEST_PASSPHRASE);
      await click('Sign in');
      await click('Pause capture & open journal');
      await page.getByText('New entry', { exact: true }).first().waitFor();
    };
    const tracksStopped = () => page.waitForFunction(() =>
      window.streams.every(stream => stream.getTracks().every(track => track.readyState === 'ended')));
    const note = page.getByLabel('Reflection');
    const search = page.getByLabel('Search journal');
    const row = page.locator('[data-list] button');
    await page.goto(owner);
    await open();
    assert.equal(await page.evaluate(() => window.streams.length), 0);
    await click('Record voice');
    await page.getByText('Recording microphone', { exact: false }).waitFor();
    await page.waitForTimeout(950);
    await click('Stop recording');
    await tracksStopped();
    await page.locator('audio').waitFor();
    assert.equal(await page.evaluate(() => window.streams[0].getVideoTracks().length), 0);
    await note.fill('Fictional orchard <em>walk</em>');
    await click('Save entry');
    await status('Saved in your vault');
    if (process.env.QUANT_JOURNAL_FIXTURE) {
      await click('Transcribe locally');
      await status('Review the transcript');
      assert.equal(await page.getByLabel('Transcript', { exact: true }).inputValue(), 'Synthetic local words');
    }
    await page.getByLabel('Transcript', { exact: true }).fill('Fictional blue sparrow');
    await click('Save changes');
    await status('Saved in your vault');
    await click('New entry');
    await search.fill('unmatched');
    await page.getByText('No matching entries.').waitFor();
    await search.fill('SPARROW');
    await row.click();
    await page.waitForFunction(() => document.querySelector('audio')?.readyState >= 1);
    assert.equal(await note.inputValue(), 'Fictional orchard <em>walk</em>');
    assert.equal(await row.locator('em').count(), 0);
    await page.locator('audio').evaluate(player => player.play());
    await click('New entry');
    await click('Record video');
    await page.getByText('Recording camera and microphone', { exact: false }).waitFor();
    await page.waitForTimeout(1100);
    await click('Stop recording');
    await tracksStopped();
    await note.fill('Synthetic sunset');
    await click('Save entry');
    await status('Saved in your vault');
    await click('New entry');
    await row.filter({ hasText: 'Synthetic sunset' }).click();
    await page.locator('[data-player] video').evaluate(player => player.play());
    await click('New entry');
    await click('Handwrite');
    const canvas = page.locator('.journal-sheet canvas').first();
    await canvas.waitFor();
    await canvas.scrollIntoViewIfNeeded();
    const bounds = await canvas.boundingBox();
    assert(bounds.height > 70);
    await page.mouse.move(bounds.x + 45, bounds.y + 50);
    await page.mouse.down();
    await page.mouse.move(bounds.x + 150, bounds.y + 95, { steps: 20 });
    await page.mouse.up();
    await note.fill('Synthetic sketch');
    const savedSheet = page.waitForRequest(r => r.url().endsWith('/journal') && r.postDataJSON().op === 'save');
    await click('Save entry');
    const doc = JSON.parse((await savedSheet).postDataJSON().draft.ink);
    assert(doc.content.some(node => node.type === 'ink' && node.attrs.strokes.length > 0));
    await status('Saved in your vault');
    await click('Sign out');
    await status('Signed out.');
    assert.equal(await page.locator('.journal-sheet, audio, video').count(), 0);
    await open();
    await row.filter({ hasText: 'Fictional orchard' }).click();
    await page.locator('audio').evaluate(player => player.play());
    assert.equal(await page.getByLabel('Transcript', { exact: true }).inputValue(), 'Fictional blue sparrow');
    await row.filter({ hasText: 'Synthetic sketch' }).click();
    await canvas.waitFor();
    assert(await canvas.evaluate(el => el.getContext('2d').getImageData(0, 0, el.width, el.height).data.some(channel => channel)));
    await click('Undo');
    assert(!await canvas.evaluate(el => el.getContext('2d').getImageData(0, 0, el.width, el.height).data.some(channel => channel)));
    await click('Delete entry');
    await status('Entry deleted.');
    await page.getByText('Synthetic sketch').waitFor({ state: 'detached' });
    await note.fill('Only synthetic text');
    await click('Save entry');
    await status('Saved in your vault');
    await click('New entry');
    await row.filter({ hasText: 'Only synthetic text' }).click();
    await note.fill('Synthetic revision');
    await click('Save changes');
    await row.filter({ hasText: 'Synthetic revision' }).waitFor();
    await click('New entry');
    await page.setViewportSize({ width: 390, height: 844 });
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    await page.evaluate(() => {
      const devices = navigator.mediaDevices;
      window.restoreDevice = devices.getUserMedia;
      devices.getUserMedia = () => Promise.reject(new DOMException('', 'NotAllowedError'));
    });
    await click('Record voice');
    await status('Permission denied');
    await page.evaluate(() => {
      navigator.mediaDevices.getUserMedia = async options => {
        await new Promise(resolve => { window.grant = resolve; });
        return window.restoreDevice(options);
      };
    });
    await click('Record voice');
    await click('Cancel recording');
    await page.evaluate(() => {
      navigator.mediaDevices.getUserMedia = window.restoreDevice;
      window.grant();
    });
    await page.waitForFunction(() => window.streams.length === 3);
    await tracksStopped();
    await click('Record voice');
    await page.getByText('Recording microphone', { exact: false }).waitFor();
    await click('Cancel recording');
    await tracksStopped();
    assert.equal(await page.locator('audio').count(), 0);
    await click('Record video');
    await page.getByText('Recording camera and microphone', { exact: false }).waitFor();
    await click('Sign out');
    await tracksStopped();
    await status('Signed out.');
    await page.clock.install();
    await open();
    await click('Record voice');
    await page.getByText('Recording microphone', { exact: false }).waitFor();
    await page.clock.fastForward(16 * 60 * 1000);
    await tracksStopped();
    await status('Your session ended.');
    assert.equal(await page.locator('.journal-sheet, audio, video').count(), 0);
    assert.equal(await page.evaluate(() => window.violations), 0);
    assert.deepEqual(faults, []);
  } finally {
    await browser.close();
  }
}

run().catch(error => { console.error(error); process.exitCode = 1; });
