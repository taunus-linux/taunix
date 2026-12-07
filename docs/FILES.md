# Files and the file chooser

## Parts

| Part | What |
|---|---|
| `libs/platform/fs` (`taunus-fs`) | file operations confined to one folder (the home), and the chooser's client |
| `apps/files`, binary `taunus-files` | the Files app |
| `apps/files`, binary `taunus-filechooser` | the same window as a chooser, for any program |

## Asking for a file

A program runs `taunus-filechooser '<request>'` and reads one line from its stdout. Rust programs call
`taunus_fs::chooser::choose` (blocking: not on the UI thread).

    request: {"mode":"open"|"open-many"|"folder"|"save", "title":"…", "name":"suggested.txt",
              "extensions":["png","jpg"], "start":"/home/pad/Pictures"}       (all but mode optional)
    answer:  {"paths":["/home/pad/Pictures/a.png"]}     nothing printed: cancelled

In `save` mode the chooser has already asked before it returns a path that exists. The chooser grants nothing: the
caller runs as the same user and does the reading and writing itself.

Why a program of ours and not `xdg-desktop-portal`: no extra service or D-Bus backend, works from every language,
and one window to keep. A portal backend that runs the same program can come later for foreign GTK/Qt apps.

The chooser holds `taunus_core::lifecycle::busy()`, so the shell ends neither it nor the app that started it for
being out of sight (the Files app holds the same while it copies). It is a program of its own name so that ending
the Files app does not end it.

First user: the browser's upload fields (`taunus-webview` asks the app, the app asks the chooser).

## Rules of the file operations

- Only below the home folder. Names starting with `.` are neither shown nor touched (settings, accounts, keys).
- Links are listed, copied, moved and deleted as links. A link leading out of the home is shown but not opened.
- Nothing is overwritten without a question (Keep both / Skip / Replace). A folder is never replaced.
- A folder cannot be copied or moved into itself.
- Copies are written beside the target under a hidden name and renamed when complete.
- Copy, move and delete run on a thread, with progress; copy and move can be cancelled.

## Limits

The voice assistant still ends every app: a copy running then stops and may leave a hidden `.taunus-part-*` file.

## Not done

Opening or previewing files, a trash, search, sorting options, USB sticks, browser downloads, a portal backend.

## Pictures and music

In the file manager (not the chooser) a tap on a picture or a sound opens it; a long press selects it.

- Pictures (png, jpg, gif, webp, bmp) fill the window; swipe or the arrows go through the folder.
- Sounds (mp3, flac, ogg vorbis, m4a/aac, wav; not opus) play in a bar below the list, one after the other through
  the folder, while you go on browsing. The player is `libs/media/player`.

`taunus-files <folder>` opens a folder, in the Files that runs already if there is one (`taunus_fs::open`).
