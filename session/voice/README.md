# taunus-voice

User daemon for the voice assistant. It listens for the wake word ("Hey Jarvis") on the little cores, records the
question until you stop speaking, transcribes it and answers with the on-device language model. The shell shows the
progress on the home screen.

- Wake word: openWakeWord models run with `tract`, from `/usr/share/taunus/voice` (downloaded at build time;
  the pretrained models are CC BY-NC-SA 4.0).
- Speech recognition: Vosk (Alpine's `vosk-api`), a small model per language (`libs/media/speech`), downloaded on
  the device to `~/.local/share/taunus/models/vosk/<code>/`: the device language's comes by itself, others from
  Settings › Display › Speech recognition (taunus-voice downloads them). Up to two languages are in use: each has
  a thread with its model that hears the question while it is spoken; at its end the one that recognised the most
  speech with the most confidence (Σ word confidence × duration) gives the text (`recognize.rs`). Built for the
  device only; PC builds test the wake word and end-of-speech detection.
- Memory: the speech models are unloaded while a language model (its own or Chat's) is loaded.

Socket: `$XDG_RUNTIME_DIR/taunus-voice.sock`, JSON lines; messages are described at the top of `src/main.rs`.

Testing without speaking into the device: `taunus-voice --feed FILE` sends raw 16 kHz mono s16le audio in place of
the microphones.

Source: `wake.rs` · `endpoint.rs` · `stt.rs` · `recognize.rs` · `speech.rs` · `main.rs`.
