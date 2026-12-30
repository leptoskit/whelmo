---
quant_app: minor
---

# Choose how much whelmo keeps of what it hears

Capture now has one choice for listening. **Off** never listens. **Only during calls** listens while you are on a call. **Rewind**, the default, always listens and keeps nothing unless you save it. **Words only** always listens, writes down what is said, and deletes the sound about two hours later. **Everything** keeps the sound too, until you delete it or for as long as you choose.

It all happens on your computer. `whelmo capture listen` does the same from a terminal, and these modes replace the Listener switch. History shows a conversation as one row that opens in full, and plays it when its sound was kept.

On the Mac, whelmo now receives Apple's speech results on a queue of its own. Before, they went to one the background service never read, so calls and saved moments timed out without a transcript. Run `whelmo capture authorize-speech` once: it asks for macOS's permission, then transcribes a made-up sentence to show that it works.
