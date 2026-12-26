# taunus-chat

Chat with a language model that runs on the device. The model runs in llama.cpp's `llama-server`,
started as a child process by `../../libs/media/llm`; it ends with the app, which frees its memory.
If the accounts service's assistant is Claude or Ollama, questions go there instead.

- Model: Qwen3 1.7B (about 1.1 GB), downloaded from the app on first use to
  `~/.local/share/taunus/models/`.
- Conversations: `~/.local/share/taunus/chats.json` (the ☰ drawer). Unsent input is kept too, so
  Chat can be ended in the background.
- `taunus-chat --prefetch` reads the model into the page cache (done by the session after startup).
- Tells `taunus-voice` while its model is loaded, so both do not fill the memory at once.

Source in `src/`, the look in `ui/`:

- `main.rs`: the window and its callbacks
- `ask.rs`: a question and its answer
- `model.rs`: who answers (download, start)
- `online.rs`: the accounts service (Claude, Ollama)
- `chats.rs`: the saved chats
- `turns.rs`: what the window shows
- `steps.rs`, `words.rs`: the rows saying what the assistant did
- `voice.rs`: telling `taunus-voice`
