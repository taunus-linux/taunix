---
sidebar_position: 5
title: Popups and surfaces
langs: [rust, ruby]
sidebar_class_name: lang-item lang-rust lang-ruby
---

# Popups and surfaces

## Popup

A sheet over the window for a short task (a password, a choice). It traps the focus; Back cancels.
It ends above the on-screen keyboard: when it is too tall, the note scrolls, then the whole card.

```slint
if Backend.asking: Popup {
    heading: @tr("wifi.password-for", Backend.network);
    note: @tr("wifi.password-note");
    cancelled => { Backend.asking = false; }
    TextField { password: true; init => { self.grab-focus(); } accepted => { … } }
    HorizontalLayout {
        Button { text: @tr("common.cancel"); kind: text; clicked => { Backend.asking = false; } }
        Button { text: @tr("common.connect"); clicked => { … } }
    }
}
```

## Dialog

A centred card for a question: `title`, `text`, `icon`, `card-width`; `dismissed()`. Buttons are children.
**The safe button comes first** (Cancel before Delete): it gets the focus, and Back answers with it.

## ConfirmDialog

The question before something is removed or cannot be undone: a `Dialog` with `confirm-text` (red, unless
`danger: false`) and `cancel-text` buttons; `confirmed()` (the only place that does anything) and `dismissed()`.

## DialogCard

Only the card of a `Dialog` (`title`, `text`, `icon`, `progress`, `progress-text`, buttons as children), for a window
that is itself the dialog (shell).

## Menu and MenuItem

A small menu (the "⋮" of a page). `Menu { closed => … }` with `MenuItem { text; icon; danger; activated => … }`
inside. Traps the focus; Back closes it.

## Glass, Wallpaper, WallpaperImage

`Wallpaper { blurred; dim; }` draws the current wallpaper; `Glass { radius; tint; opaque; }` a frosted surface over
it. Used by the shell; apps normally use `Theme.background` and `Theme.surface`.

## Toast and Hud

`Toast { text; icon; }`: a short message at the bottom. `Hud { icon; title; sub; level; }`: the info
banner from the top (shell); with `level` (0..1) it has a bar.

## AppIcon

A home-screen tile: `icon`, `name`; `clicked()`.
