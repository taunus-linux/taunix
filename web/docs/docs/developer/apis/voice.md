---
sidebar_position: 6
title: Voice service
---

# Voice service: `taunus-voice`

Listens for the wake word ("Hey Jarvis") on the little CPU cores, records the question until the speaker stops,
transcribes it on the device and answers it (the on-device model, or [accountsd](accountsd#the-assistant)). The
shell shows it in its voice panel, and the answer is read out (Piper voices, on the device).

Socket `$XDG_RUNTIME_DIR/taunus-voice.sock`, JSON lines, sent to every client:

```json
{"voice": "listening" | "transcribing" | "thinking" | "answering" | "speaking" | "done" | "idle"}
{"heard": "what the user said"}
{"answer": "the answer so far"}
{"error": "…"}
```

From clients:

| Message | |
|---|---|
| `{"llm": "loading" \| "ready"}` | another program holds a language model (Chat): voice frees its speech model meanwhile. Closing the connection means the model is gone. |
| `{"cancel": true}` | stop (the panel was dismissed, the device locked) |
| `{"quiet": true}` | stop reading the answer out; the answer stays |
| `{"speech": "list"}` | the speech recognition languages, as `{"speech": …}` |
| `{"speech_download": code}`, `speech_cancel`, `speech_remove` | manage a language |
| `{"speech_active": code, "on": bool}` | use a language or stop using it |
| `{"speak_answers": bool}` | read answers out or not |
| `{"feed": "/path/16k-s16le-mono.raw"}` | tests: that audio instead of the microphones (`taunus-voice --feed FILE`) |

Memory is tight: only one large model is in memory at a time.

//2bi: apps can register voice intents ("set a timer", "open
…") instead of the assistant knowing every app.
