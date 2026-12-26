# taunus-voice

User daemon for the voice assistant. It listens for the wake word ("Hey Jarvis") on the little
cores, records the question until you stop speaking, transcribes it, answers with the on-device
language model (or the online assistant) and reads the answer out. The shell shows the progress on
the home screen.

- Wake word: openWakeWord models run with `tract`, from `/usr/share/taunus/voice` (downloaded at
  build time; the
  pretrained models are CC BY-NC-SA 4.0).
- Speech recognition: Vosk (Alpine's `vosk-api`), a small model per language (`libs/media/speech`),
  downloaded on the device to `~/.local/share/taunus/models/vosk/<code>/`: the device language's comes by itself,
  others from Settings › Display › Speech recognition (taunus-voice downloads them). Up to two
  languages are in use: each has a thread with its model that hears the question while it is spoken;
  at its end the one that recognised the most speech with the most confidence (Σ word confidence ×
  duration) gives the text (`recognize.rs`). Built for the device only; PC builds test the wake word
  and end-of-speech detection.
- Spoken answers (`tts/`): the answer is read out in the language the question was heard in,
  sentence by sentence
  (each plays through `pw-play` while the next is made). Phonemes from espeak-ng (linked), then the
  language's Piper voice (VITS in ONNX, `~/.local/share/taunus/models/piper/<code>.onnx` +
  `.onnx.json`) run by Alpine's onnxruntime through `ort`, opened at run time (without it, or
  without a voice, answers are only shown). A voice comes with its language's download (~63 MB);
  Settings › Display › Speech › "Read answers aloud" turns it off (settings.json `speak_answers`).
  The shell's panel shows "Speaking" and a stop button (`{"quiet":true}`); the wake word or
  dismissing the panel stops it too. The voice stays loaded 2 minutes after speaking.
- Memory: the speech models are unloaded while a language model (its own or Chat's) is loaded.

Socket: `$XDG_RUNTIME_DIR/taunus-voice.sock`, JSON lines; messages are described at the top of
`src/main.rs`.

Testing without speaking into the device: `taunus-voice --feed FILE` sends raw 16 kHz mono s16le
audio in place of the microphones.

Source: `main.rs` (start) · `assistant.rs` (state, event loop) · `listen.rs` · `answer.rs` ·
`requests.rs` · `clients.rs` · `wake.rs` · `endpoint.rs` · `stt.rs` · `recognize.rs` · `speech.rs` ·
`tts/` (`espeak.rs`, `piper.rs`, `play.rs`) · `online.rs` · `io.rs`.
