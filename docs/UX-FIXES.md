# UX fixes: the design

Implemented on 2026-12-26; what is open is in [TODO.md](TODO.md) §5.

One solution for each item of the audit in [DESIGN.md](DESIGN.md#audit), checked against the code of
2026-12-26. The numbers are the audit's. Decisions (D1–D16) are in DESIGN.md §17.

Fix the shared widget first, so every app gets it, then the screens.

## Shared widgets (`libs/ui/theme`)

| # | Solution |
|---|---|
| 1 | `Popup` ends 16 px above the keyboard. Too tall: the note shrinks first and scrolls; if that is not enough the whole card scrolls. Fields and buttons keep their size. User name and password sit side by side (iCloud, calendar server), which saves a row. |
| 4, 25 | `Page` keeps its `PageHeader` still and scrolls only the content below it. `ScrollFades` draws 24 px of background over the edge where more follows. The Settings sidebar and the Calendar agenda use the same parts. |
| 6 | `title` grows with 0.75 of the text step (was 0.5). |
| 7 | Group footers, account notes and weekday names use `text-dim`. `text-faint` stays for disabled things, placeholders, chevrons and days of other months. |
| 12 | `FormField`: a label (caption 600) above a `TextField`; the placeholder is only an example. Every account form uses it. |
| 13 | A disabled `ListRow` is at 38 % as a whole. A row that is only busy is not dimmed. |
| 14 | A `danger` row's icon chip is `Theme.danger` too. |
| 23 | `Popup` and `Dialog` fade and scale in (0.96 → 1, `Theme.normal`). They close at once, so the effect of the answer is seen immediately. Two scrims only: `scrim` (modals) and `scrim-light` (half: menus, voice panel). |
| 29 | `DialogCard` is the one card for questions: `Dialog` and the shell's `DialogWindow` both use it, with the optional progress bar. `Hud` is the one banner: the shell's `HudWindow` only slides it. `Chip` marks "Now" in Calendar. Setup's accessibility card is a `Popup`. |
| 37 | The lift of a covered `TextField` uses `Theme.normal`. Forms are popups (#1, #30), so no field on a page needs it at the default size; it stays as the safety net. |

## Settings

| # | Solution |
|---|---|
| 2 | Tapping an allowed computer asks "Remove …?" (`ConfirmDialog`). No chevron. |
| 3 | Google's sheet ends at the keyboard, or 24 px above the bottom edge. Until the page has drawn: `surface`, a centred spinner and "Opening Google…". |
| 4 | Accounts uses the header arrow like every other sub-page. The text button is gone; "Cancel" on the sheet has no arrow glyph. |
| 5 | Restart, Power off and Remove account ask in a `ConfirmDialog` over the page. Restart is `filled`, the others `danger`. |
| 8, 34 | Without an app registration the Microsoft row is disabled: "Not available on this device". The jargon moves to `session/accounts/README.md`. With it the popup whose only button was a wrong "Cancel" goes away. |
| 9 | Sidebar: the title stays, rows are 56 px at every text size, gaps are 12 px, and a fade shows that more follows. (14 entries cannot fit 800 px at any size that is still easy to hit.) |
| 10 | The connected network has its check mark. |
| 11 | The device list is always there while Bluetooth is on. Its last row says "Searching…" with a spinner, or "No devices found yet" with the hint to use pairing mode. |
| 16 | `taunus-settings accounts add` opens the list of account kinds. When the account is added, or on Back, the app that asked comes back. |
| 17 | Screen off: `dark-mode`. Launcher apps: `apps`. Pictures: a new `image` icon. `grid-view` means layout bounds only. |
| 19 | Accounts has no second title; the "service is not running" note is the group's footer, in red. |
| 20 | "Change passcode…" has the `pin` icon. |
| 22 | Volume and brightness show "NN %"; the volume icon is `volume-off` at 0. |
| 30 | The Wi-Fi password is asked in the same popup as in Setup, with "Cancel" instead of "Skip". |
| 33 | Footers are one or two short sentences. |
| 36 | Already done: Display has no "Turn screen off". |

## Calendar

| # | Solution |
|---|---|
| 15 | Tapping the next event shows its day. Refresh is a button in the header, a spinner while syncing. The sync status is the subtitle of "Accounts". |
| 18 | The agenda starts 24 px below its header, like Settings. |
| 31 | "Can't reach the accounts service" in red under "Accounts"; the refresh button is hidden meanwhile. |
| 32 | Without accounts the header says only "Today", and the empty text is one sentence. |

## Shell

| # | Solution |
|---|---|
| 5 | Restart and Power off in the home menu ask in the shell's dialog. Its buttons are the verbs, not Yes and No. The body says who asks (the assistant) or what happens. |
| 21 | The indicator's target is at least 48 px. Labels use `Theme.body` and follow the text size, rows grow with them, entries not in use have a dim dot that can still be seen, and the right margin is at least 16 px. It still folds out over the gear: like a menu, a tap anywhere else closes it. |
| 24 | `@` is on the letters, for every field: the window library (winit) only passes on whether a field is a password, so the keyboard cannot know that one wants an e-mail address. Holding `.` offers `/ : - _`. The numpad's backspace becomes `/`. |
| 26 | The double-tap area fills the home screen. |
| 27 | The wallpaper is dimmed as much as its brightest parts need for white text at 4.5:1, and never less than the 22 % of today. |
| 28 | "Clear all" shows the press like the screenshot button. "Swipe a card up to close it" stands below until it has been done once. |
| 35 | Power menu: radius 28 with rows of 20, and a calmer glass (`tint: 1.4`). |

## Not solved here

- #21, the stray mark under the open panel, and #28, a tap that once opened another app: neither could be
  found in the code. They need a picture or steps from the device.
