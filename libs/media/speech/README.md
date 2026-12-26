# taunus-speech

The speech recognition models (Vosk) and voices for spoken answers (Piper): the catalog, what is on
the device, which languages are used, download and remove. Used by `taunus-voice` (does the work)
and Settings.

| Call | Gives | Fails |
|---|---|---|
| `MODELS`, `find(code)` | catalog entry of a language | `None`: no model for that code |
| `installed(dir)` | codes of the models on the device | a missing folder is empty |
| `download(dir, model, progress)` | model in `dir/<code>/` | message: server, network, disk, not a model, stopped |
| `remove(dir, code)` | model deleted | unknown code, or not deleted |
| `active(..)`, `in_use()` | at most `MAX_ACTIVE` languages | empty if nothing is on the device |
| `set_active(code, on)` | `true`: saved | `false`: not possible; `Err`: settings not saved |
| `voice(code)`, `download_voice(..)`, `voice_files(..)` | the language's voice | `None` / message |
| `remove_voice(dir, code)` | voice deleted | logged on stderr |

`progress(got, total)` gets bytes (`total` 0 if unknown); returning `false` stops the download.
