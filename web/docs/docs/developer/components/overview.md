---
sidebar_position: 1
title: Overview
langs: [rust, ruby]
sidebar_class_name: lang-item lang-rust lang-ruby
---

# UI components

The Taunus design system is a Slint library in `libs/ui/theme/slint`, imported as one file:

```slint
import { Theme, Icon, Button, ListGroup, ListRow, Page, Popup, … } from "@taunus/index.slint";
```

Every widget:

- takes its colours, sizes and timings from [`Theme`](tokens), so it follows the wallpaper, the text size and the
  animations setting;
- is a **focus stop** if it can be activated, and draws its own focus ring (tab) or inverse highlight (TV);
- has `form-factor: auto | tab | tv` to pin its look ([Keys, remote and form factors](../apps/focus-and-form-factors)).

| Page | Widgets |
|---|---|
| [Tokens](tokens) | `Theme`, `Icon`, `FormFactor` |
| [Buttons and values](controls) | `Button`, `IconButton`, `Switch`, `Slider`, `StepSlider`, `Segmented`, `TimeStepper`, `TimePicker`, `TextField`, `Tappable` |
| [Lists and pages](lists) | `Page`, `PageHeader`, `ListGroup`, `ListRow`, `ControlRow`, `Scroller` |
| [Popups and surfaces](surfaces) | `Popup`, `Dialog`, `ConfirmDialog`, `Menu`, `MenuItem`, `Glass`, `Wallpaper`, `Toast`, `Hud`, `AppIcon` |
| [Motion, passcode, camera](more) | `PushStack`, `PushPage`, `Hero`, `PasscodePrompt`, `Keypad`, `CameraView`, `Spinner`, `Chip`, `DoubleTap`, focus helpers |

The library also exports `NumberWheel`, `MapView`, `NavPill` (shell) and `FpsOverlay`.

`cargo run --release -p taunus-gallery` shows all of them live.

//2bi: this reference is generated from doc comments in the `.slint` files, so it can't drift from the code.
