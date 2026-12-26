// Imported only by the local owner Wasm. All dynamic text goes through textContent
// or value. No storage, navigation, speech service or ambient capture.
const sessions = new WeakMap();
const limit = 8 * 1024 * 1024;
const stopTracks = stream => stream?.getTracks().forEach(track => track.stop());
const date = timestamp => new Date(timestamp).toLocaleString(undefined, {
  dateStyle: 'medium', timeStyle: 'short',
});

function playbackBlob({ mime, data }) {
  return new Blob([Uint8Array.from(atob(data), c => c.charCodeAt(0))], { type: mime });
}

async function encode(blob) {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = '';
  for (let i = 0; i < bytes.length; i += 32768) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 32768));
  }
  return { mime: blob.type, data: btoa(binary) };
}

// Canvist stores each stroke in a 1000-unit-wide sheet. Project pointer
// input into those coordinates so reopening at another width is lossless.
function drawing(canvas, model, changed) {
  const ctx = canvas.getContext('2d');
  ctx.lineCap = ctx.lineJoin = 'round';
  ctx.strokeStyle = '#231d55';
  ctx.lineWidth = 4;
  let pointer, points;
  function paint(path) {
    ctx.beginPath();
    ctx.moveTo(path[0], path[1]);
    for (let i = 0; i < path.length; i += 2) ctx.lineTo(path[i], path[i + 1]);
    ctx.stroke();
  }
  function strokes() {
    const block = JSON.parse(model.document()).content.find(node => node.type === 'ink');
    return block.attrs?.strokes ?? [];
  }
  function render() {
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    for (const stroke of strokes()) paint(stroke.points);
  }
  function move(event) {
    if (pointer !== event.pointerId) return;
    const rect = canvas.getBoundingClientRect();
    const x = (event.clientX - rect.left) * canvas.width / rect.width;
    const y = (event.clientY - rect.top) * canvas.height / rect.height;
    points.push(x, Math.max(0, Math.min(canvas.height, y)));
    paint(points.slice(-4));
  }
  canvas.onpointerdown = event => {
    if (pointer !== undefined || event.button !== 0) return;
    canvas.setPointerCapture(event.pointerId);
    pointer = event.pointerId;
    points = [];
    move(event);
  };
  canvas.onpointermove = move;
  canvas.onpointerup = event => {
    if (pointer !== event.pointerId) return;
    move(event);
    pointer = undefined;
    model.stroke(new Float32Array(points));
    changed();
  };
  canvas.onlostpointercapture = event => {
    if (pointer === event.pointerId) { pointer = undefined; render(); }
  };
  render();
  return {
    undo() { model.undo(); render(); },
    document() { return strokes().length ? model.document() : null; },
    free() { canvas.remove(); model.free(); },
  };
}

export function unmount(root) {
  sessions.get(root)?.dispose();
  sessions.delete(root);
  root.replaceChildren();
}

export function mount(root, api, expires) {
  const get = selector => root.querySelector(selector);
  const listen = new AbortController();
  let active = false, disposed = false, busy = false, epoch = 0;
  let ticker, lastPulse, pendingPulse = false;
  let key, sheet, clip, url, take, dirty, recorded, cursor;
  root.innerHTML = `
    <div class="journal-intro">
      <div><h2>Private journal</h2>
        <p>Voice, video, handwriting and text. Opening pauses background capture on this computer until you resume it.</p>
      </div>
      <button class="primary" data-open>Pause capture &amp; open journal</button>
    </div>
    <div class="journal-page" hidden>
      <header class="journal-head">
        <div><h1>Journal</h1><p>Only you · Background capture paused</p></div>
        <button data-close>Close journal</button>
      </header>
      <div class="journal-grid">
        <section class="journal-editor">
          <h2 data-heading>New entry</h2>
          <div class="actions" data-inputs>
            <button class="primary" data-voice>Record voice</button>
            <button data-video>Record video</button>
            <button data-write>Handwrite</button>
          </div>
          <p class="journal-hint" data-limits>Voice uses your microphone. Video also uses your camera. Record only with consent. Up to 5 minutes or 8 MiB.</p>
          <div data-live hidden>
            <strong aria-live="polite"></strong> <time></time>
            <video muted autoplay playsinline hidden></video>
            <div class="actions"><button data-stop>Stop recording</button><button data-cancel>Cancel recording</button></div>
          </div>
          <div data-player></div>
          <div class="actions" data-media hidden>
            <button data-remove>Remove recording</button>
            <button data-recognize>Transcribe locally</button>
          </div>
          <label data-words hidden>Transcript<textarea rows="4" maxlength="16000"></textarea></label>
          <label>Reflection<textarea data-note rows="5" maxlength="16000" placeholder="How are you feeling? What happened today?"></textarea></label>
          <div data-paper hidden>
            <div class="actions"><strong>Canvist</strong><button data-undo>Undo</button><button data-clear>Remove sheet</button></div>
            <div class="journal-sheet" aria-label="Handwritten note"></div>
          </div>
          <div class="actions" data-changes>
            <button class="primary" data-save>Save entry</button>
            <button data-new>New entry</button>
            <button data-delete hidden>Delete entry</button>
          </div>
          <p class="journal-hint">Saved in this vault until you delete it. No sync or agent access. Closing or hiding this tab discards unsaved changes. <span data-expiry></span></p>
        </section>
        <aside>
          <h2>Past entries</h2>
          <input type="search" maxlength="128" aria-label="Search journal" placeholder="Search notes and transcripts">
          <div data-list></div>
          <button data-more hidden>Show older entries</button>
        </aside>
      </div>
    </div>
    <p class="notice" role="status"></p>`;
  for (const field of root.querySelectorAll('input, textarea')) {
    field.autocomplete = 'off';
    field.spellcheck = false;
    field.setAttribute('autocorrect', 'off');
  }
  const note = get('[data-note]'), words = get('[data-words] textarea');
  const live = get('[data-live]'), preview = live.querySelector('video');
  const notice = message => { get('.notice').textContent = message; };
  const button = (name, handler) => { get('[data-' + name + ']').onclick = handler; };
  const valid = id => !disposed && id === epoch;
  const supported = navigator.mediaDevices?.getUserMedia && window.MediaRecorder?.isTypeSupported;
  const format = kind => supported && ['mp4', 'webm'].map(ext => kind + '/' + ext)
    .find(mime => MediaRecorder.isTypeSupported(mime));
  get('[data-expiry]').textContent = 'Session ends at ' + new Date(expires).toLocaleTimeString() + '.';

  function controls() {
    get('[data-voice]').disabled = !format('audio');
    get('[data-video]').disabled = !format('video');
    get('[data-inputs]').hidden = Boolean(take || (clip && sheet));
    get('[data-limits]').hidden = Boolean(clip);
    get('[data-voice]').hidden = get('[data-video]').hidden = Boolean(clip);
    get('[data-write]').hidden = Boolean(sheet);
    get('[data-media]').hidden = !clip;
    get('[data-words]').hidden = (!clip || !key) && !words.value;
    // Put the immediate save action beside playback after a first take.
    const parent = get(clip && !key ? '[data-media]' : '[data-changes]');
    if (get('[data-save]').parentNode !== parent) parent.prepend(get('[data-save]'));
    get('[data-new]').textContent = key ? 'New entry' : 'Discard draft';
    get('[data-recognize]').hidden = !key || recorded || !clip?.type.startsWith('audio/');
    get('[data-delete]').hidden = !key;
    get('[data-save]').disabled = Boolean(take);
    get('[data-heading]').textContent = key ? 'Edit entry' : 'New entry';
    get('[data-save]').textContent = key ? 'Save changes' : 'Save entry';
  }

  function releaseClip() {
    const player = get('[data-player] > *');
    if (player) {
      player.pause();
      player.removeAttribute('src');
      player.load();
      player.remove();
    }
    if (url) URL.revokeObjectURL(url);
    url = clip = null;
  }

  function play(blob) {
    releaseClip();
    clip = blob;
    const player = document.createElement(blob.type.startsWith('video/') ? 'video' : 'audio');
    player.controls = true;
    player.playsInline = true;
    player.disableRemotePlayback = true;
    player.disablePictureInPicture = true;
    player.setAttribute('controlsList', 'nodownload noremoteplayback');
    player.onerror = () => { if (player.isConnected) notice('This browser cannot play this recording.'); };
    url = URL.createObjectURL(blob);
    player.src = url;
    get('[data-player]').append(player);
  }

  function cancel() {
    const previous = take;
    take = null;
    if (previous) {
      clearInterval(previous.timer);
      if (previous.recorder?.state === 'recording') previous.recorder.stop();
      stopTracks(previous.stream);
    }
    preview.srcObject = null;
    live.hidden = true;
    controls();
  }

  function stop() {
    if (take?.recorder?.state !== 'recording') return;
    take.recorder.stop();
    stopTracks(take.stream);
    get('[data-stop]').disabled = true;
  }

  async function record(kind) {
    if (take || busy || clip || !active || !format(kind)) return;
    const video = kind === 'video';
    const current = take = {};
    controls();
    notice('');
    live.hidden = false;
    live.querySelector('strong').textContent = video ? 'Waiting for camera and microphone permission' : 'Waiting for microphone permission';
    live.querySelector('time').textContent = '';
    preview.hidden = true;
    get('[data-stop]').disabled = true;
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: true, video: video && { width: { ideal: 640 }, height: { ideal: 480 }, facingMode: 'user' },
      });
      if (take !== current) return stopTracks(stream);
      if (document.hidden || Date.now() >= expires || Date.now() - lastPulse > 12000) {
        stopTracks(stream);
        return close('Journal closed to protect your privacy.');
      }
      current.stream = stream;
      const mime = format(kind);
      const recorder = current.recorder = new MediaRecorder(stream, {
        mimeType: mime, audioBitsPerSecond: 64000, videoBitsPerSecond: 600000,
      });
      let size = 0;
      const chunks = [];
      recorder.ondataavailable = event => {
        if (take !== current) return;
        size += event.data.size;
        if (size <= limit) chunks.push(event.data);
        if (size >= limit - 512 * 1024) stop();
      };
      recorder.onerror = () => {
        if (take === current) { cancel(); notice('Recording failed. Check the device and try again.'); }
      };
      recorder.onstop = () => {
        if (take !== current) return;
        cancel();
        if (!size || size > limit) return notice('Recording empty or too large. Try a shorter take.');
        play(new Blob(chunks, { type: mime }));
        dirty = recorded = true;
        controls();
        notice(video ? 'Recording stopped. Review before saving.' : 'Recording stopped. Save to enable local transcription.');
      };
      for (const track of stream.getTracks()) track.onended = () => { if (take === current) stop(); };
      if (video) { preview.hidden = false; preview.srcObject = stream; }
      recorder.start(500);
      get('[data-stop]').disabled = false;
      live.querySelector('strong').textContent = video ? '● Recording camera and microphone' : '● Recording microphone';
      const start = performance.now();
      current.timer = setInterval(() => {
        const elapsed = Math.floor((performance.now() - start) / 1000);
        live.querySelector('time').textContent = Math.floor(elapsed / 60) + ':' + String(elapsed % 60).padStart(2, '0');
        if (elapsed >= 300) stop();
      }, 250);
    } catch (error) {
      if (take !== current) return;
      cancel();
      notice(error.name === 'NotAllowedError' ? 'Permission denied. Check this site’s device permissions or write instead.'
        : 'Could not start recording. Check device availability or use text or handwriting.');
    }
  }

  function clearSheet() {
    sheet?.free();
    sheet = null;
    get('[data-paper]').hidden = true;
  }

  function write(saved) {
    get('[data-paper]').hidden = false;
    try {
      const canvas = document.createElement('canvas');
      canvas.width = 1000;
      canvas.height = 600;
      canvas.setAttribute('aria-label', 'Draw with a pen, finger or mouse');
      const model = api.sheet(saved);
      try {
        sheet = drawing(canvas, model, () => { dirty = true; });
      } catch {
        model.free();
        throw new Error('Invalid sheet');
      }
      get('.journal-sheet').append(canvas);
    } catch {
      get('[data-paper]').hidden = true;
      throw new Error('Handwriting unavailable');
    }
    controls();
  }

  function reset() {
    cancel();
    releaseClip();
    clearSheet();
    key = null;
    get('[aria-current="true"]')?.removeAttribute('aria-current');
    dirty = recorded = false;
    note.value = words.value = '';
    controls();
  }

  function discard() {
    return (!dirty && !take) || confirm('Discard unsaved changes and any recording in progress?');
  }

  function close(message) {
    active = false;
    epoch++;
    clearInterval(ticker);
    reset();
    get('input').value = '';
    get('[data-list]').replaceChildren();
    cursor = null;
    get('.journal-page').hidden = true;
    get('.journal-intro').hidden = false;
    root.classList.remove('is-open');
    root.querySelector('.journal-grid').inert = busy = false;
    get('[data-open]').disabled = false;
    notice(message);
    if (!disposed) api.refresh();
  }

  async function run(work) {
    if (busy || disposed) return;
    const id = epoch;
    root.querySelector('.journal-grid').inert = busy = true;
    notice('');
    try {
      await work(id);
    } catch (error) {
      if (valid(id)) notice(error === 409 ? 'Entry changed or was deleted. Reopen it before editing.'
        : error === 400 || error === 413 ? 'Check that the entry has content and fits the size limits.'
        : 'Could not complete this action. Check your local vault and try again.');
    } finally {
      if (valid(id)) {
        root.querySelector('.journal-grid').inert = busy = false;
        get('[data-open]').disabled = false;
      }
    }
  }

  function read(row) {
    if (!discard()) return;
    if (take) cancel();
    run(async id => {
      const { entry } = await api.request({ op: 'read', key: row.key });
      if (!valid(id)) return;
      reset();
      if (entry.ink) write(entry.ink);
      if (entry.recording) play(playbackBlob(entry.recording));
      key = row.key;
      note.value = entry.note;
      words.value = entry.transcript;
      controls();
      get('[data-heading]').textContent = date(row.created);
      for (const item of root.querySelectorAll('[data-list] button')) {
        item.setAttribute('aria-current', String(item.dataset.entry === key.id));
      }
      get('.journal-editor').scrollIntoView({ block: 'nearest' });
    });
  }

  let searchId = 0;
  async function list(older = false) {
    const id = epoch, sequence = ++searchId;
    try {
      const { page } = await api.request({ op: 'list', query: get('input').value, before: older ? cursor : null });
      if (!valid(id) || sequence !== searchId) return;
      const rows = get('[data-list]');
      if (!older) rows.replaceChildren();
      if (!older && !page.length) rows.textContent = get('input').value ? 'No matching entries.' : 'Your first entry will appear here.';
      for (const row of page) {
        const item = document.createElement('button');
        const meta = document.createElement('small');
        const kind = row.mime?.startsWith('audio/') ? 'Voice' : row.mime ? 'Video' : row.handwritten ? 'Handwriting' : 'Text';
        meta.textContent = date(row.created) + ' · ' + kind;
        item.append(meta, row.preview || (row.handwritten ? 'Handwritten note' : kind + ' note'));
        item.dataset.entry = row.key.id;
        item.setAttribute('aria-current', String(key?.id === row.key.id));
        item.onclick = () => read(row);
        rows.append(item);
      }
      cursor = page.at(-1)?.key;
      get('[data-more]').hidden = page.length < 25;
    } catch {
      if (valid(id)) notice('Could not load your entries. Try searching again.');
    }
  }

  async function pulse(id) {
    if (!valid(id)) return;
    if (Date.now() - lastPulse > 12000 || Date.now() >= expires) return close('Journal closed to protect your privacy.');
    if (pendingPulse) return;
    pendingPulse = true;
    try {
      await api.request({ op: 'pulse' });
      if (valid(id)) lastPulse = Date.now();
    } catch {
      if (valid(id)) close('Journal closed because the private session ended.');
    } finally {
      pendingPulse = false;
    }
  }

  button('open', () => run(async id => {
    get('[data-open]').disabled = true;
    notice('Pausing background capture…');
    await api.request({ op: 'open' });
    if (!valid(id)) return;
    if (document.hidden) return close('Journal closed while the tab was hidden.');
    active = true;
    lastPulse = Date.now();
    ticker = setInterval(() => pulse(id), 4000);
    root.classList.add('is-open');
    get('.journal-intro').hidden = true;
    get('.journal-page').hidden = false;
    controls();
    notice(format('audio') && format('video') ? '' : 'Some recording options are unavailable in this browser. You can still write.');
    await list();
  }));
  button('close', () => { if (discard()) close('Background capture stays paused. Resume in whelmo after 20 seconds.'); });
  button('voice', () => record('audio'));
  button('video', () => record('video'));
  button('stop', stop);
  button('cancel', () => { cancel(); notice('Recording discarded.'); });
  button('remove', () => { releaseClip(); dirty = recorded = true; controls(); });
  button('write', () => { try { write(); } catch { notice('Canvist could not open. You can still type.'); } });
  button('undo', () => { sheet.undo(); dirty = true; });
  button('clear', () => { clearSheet(); dirty = true; controls(); });
  button('new', () => { if (discard()) { reset(); notice(''); } });
  button('more', () => list(true));
  get('input').oninput = () => {
    get('[data-more]').hidden = true;
    list();
  };
  note.oninput = words.oninput = () => { dirty = true; };
  button('save', () => run(async id => {
    if (take) return;
    const ink = sheet?.document() ?? null;
    const recording = clip ? await encode(clip) : null;
    if (!valid(id)) return;
    const draft = { note: note.value, transcript: words.value, ink, recording };
    if (!draft.note.trim() && !draft.transcript.trim() && !ink && !clip) return notice('Write or record something first.');
    const { saved } = await api.request({ op: 'save', key, draft });
    if (!valid(id)) return;
    key = saved;
    recorded = dirty = false;
    controls();
    notice('Saved in your vault.');
    get('input').value = '';
    await list();
  }));
  button('delete', () => {
    if (!confirm('Permanently delete this entry, including its recording, handwriting and transcript?')) return;
    if (take) cancel();
    run(async id => {
      await api.request({ op: 'delete', key });
      if (!valid(id)) return;
      reset();
      notice('Entry deleted.');
      await list();
    });
  });
  button('recognize', () => {
    if (words.value && !confirm('Replace the transcript with a local transcription?')) return;
    run(async id => {
      notice('Transcribing on this computer…');
      const result = await api.request({ op: 'transcribe', key });
      if (!valid(id)) return;
      if (result === 'unavailable') return notice('Local recognition unavailable. Check your model, speech permissions or audio format.');
      if (!result.transcript) return notice('No speech detected.');
      words.value = result.transcript;
      dirty = true;
      notice('Review the transcript and save changes to keep it.');
    });
  });
  document.addEventListener('visibilitychange', () => {
    if (document.hidden && (active || busy)) close('Journal closed when the tab was hidden. Unsaved changes were discarded.');
  }, { signal: listen.signal });
  sessions.set(root, { dispose() {
    disposed = true;
    listen.abort();
    close('');
    api.free();
  } });
}
