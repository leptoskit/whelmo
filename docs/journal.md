# Private journal

In the [local owner console](deployment-plan.md#local-product-web-gateway),
sign in and choose **Pause capture & open journal**. This stops this computer’s
background capture, including Rewind and screen capture, before showing entries.
It replaces any timed pause. It does not stop other devices or other apps.

1. Choose **Record voice** and allow microphone access. Only the microphone
   is requested. Check the recording indicator and timer, then choose
   **Stop recording**. Play the take and choose **Save entry** to keep it.
   **Cancel recording** drops the current take.
2. After saving a voice note, choose **Transcribe locally** to ask the
   daemon for a draft. Review it and choose **Save changes**. Recognition
   is optional. An unavailable recognizer leaves the recording playable.
3. **Record video** requests camera and microphone together and shows a
   muted preview. Check who is in range and get consent before recording.
   Each entry holds one recording, up to five minutes or 8 MiB, whichever
   comes first. The recorder stops just before the byte limit when possible.
   A browser that delivers a larger final chunk may require a shorter take.
4. Type in **Reflection** or choose **Handwrite** and use a pen, finger or
   mouse. Canvist stores editable strokes and supports **Undo** after
   reopening. A caption makes a drawing searchable.
5. Choose a date or preview under **Past entries** to reopen, play or edit it.
   Search matches literal substrings in reflections and transcripts, with
   ASCII case folding. It does not recognize handwriting or index video.
   **Remove recording** takes the media out of the draft. Save changes to
   apply the removal. **Delete entry** asks for confirmation and removes
   the entire saved entry.

Save before closing or hiding the tab. The journal clears unsaved drafts
and stops devices when hidden, closed, signed out or expired. The owner
session lasts 15 minutes. A lost connection can also close the journal.
**Background capture stays paused**, including after a daemon restart.
After closing the journal, wait 20 seconds for the privacy guard to lapse,
then resume in the desktop app or with `whelmo capture resume`.

## Availability and privacy

The journal ships in the development `web` target on the owner’s computer
with a Unix socket. Use the matching gateway and daemon. There is no
native desktop, Windows, phone or watch journal screen. Use a browser
with MediaRecorder and MP4 or WebM support. Device permissions, codecs
and playback depend on the browser and OS. The browser never requests
devices on sign-in or on opening an entry.

Voice recognition uses the daemon’s local configuration. Linux needs
FFmpeg, whisper.cpp and a configured model. macOS needs MP4 audio and
a configured Whisper build or authorized on-device Apple speech recognition.
There is no cloud fallback. The existing local recognizers can stage
plaintext temporary files while running. Use trusted local tools and a
private temporary directory. An interrupted process may leave files behind.

The journal uses its own table in the SQLCipher vault. Attachments, Canvist
documents and transcripts stay together until edited or deleted. They never
enter shared records, media downloads, ambient transcription, agent search,
learning, phone uploads or Drive sync. Existing grants, including `audio:raw`,
cannot read them. History purge and rolling media expiry do not remove
journal entries. Deletion is logical and does not erase snapshots, backups
or old encrypted database pages. Protect vault backups accordingly.

## Local verification

Run the [web build](deployment-plan.md#local-product-web-gateway), then use
Playwright Chromium with fake media and a temporary vault. Linux uses real
FFmpeg decoding and a fixture in place of the speech model.

```sh
cargo test --locked -p quant_store -p quant_daemon journal
cargo test --locked -p quant_web_server
npm ci
npx playwright install chromium --only-shell
cargo test --locked -p quant_web_server --test browser journal_in_browser -- --ignored --nocapture
```

Before release, check actual microphone and camera indicators, interruptions,
playback and recognition on each supported OS and browser with synthetic
content and no bystanders. Confirm that the daemon stays paused after a
restart, then explicitly resume capture once the journal has closed.
