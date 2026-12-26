---
sidebar_position: 3
title: Buttons and values
langs: [rust, ruby]
sidebar_class_name: lang-item lang-rust lang-ruby
---

# Buttons and values

All of these are focus stops. OK (Enter, Space) activates on release; value controls take Left/Right.

## Button

```slint
Button { text: @tr("x.save"); kind: ButtonKind.filled; clicked => { … } }
```

| Property | |
|---|---|
| `text`, `icon` | label and optional leading icon |
| `kind` | `filled` (main action), `tonal`, `text` (quiet), `danger` |
| `clicked()` | |

## IconButton

A round icon button. `icon`, `color`, `filled` (accent circle), `size` (default 48 px), `label` (for screen
readers, required), `flush` (no padding, aligns with an edge); `clicked()`.

## Switch

`checked`; `toggled(bool)`. Inside a `ListRow` use `trailing: switch` instead: the whole row is the target.

## Slider

`value` (0–1), `minimum`, `icon`, `label`. `moved(float)` while dragging or on each key press; `released()` at the
end (save then). Left/Right step by 5 %.

## StepSlider

A slider with steps (text size, timeouts): `steps` (labels), `step` (index), `label`. `preview(int)` while moving,
`changed(int)` at the end.

## Segmented

A row of choices: `options: [string]`, `selected: int`, `label`; `changed(int)`. One focus stop; Left/Right
change the choice.

## TimeStepper

Minutes with − and + : `minutes`, `step`, `label`; `changed(int)`.

## TimePicker

Big hours and minutes (and seconds) on wheels, for the main thing a screen sets (an alarm, a timer):

```slint
TimePicker {
    hour <=> Backend.hour;
    minute <=> Backend.minute;
    seconds: true;                    // a third wheel
    second <=> Backend.second;
    hour-unit: @tr("x.hours");        // optional captions under the numbers
}
```

- Touch: drag a number like a list, tap the faded number above or below, or use a mouse wheel.
- Keys and remote: each number is a focus stop. OK starts editing it, Up/Down change it, Left/Right edit the
  neighbouring number, OK or Back stop editing.
- `changed()` after every change. One wheel alone is `NumberWheel` (`value`, `max`, `label`).

## TextField

```slint
TextField {
    placeholder: @tr("x.name");
    text <=> Backend.name;
    accepted => { … }        // Enter
}
```

| Property | |
|---|---|
| `text`, `placeholder` | |
| `password` | hides the text, with a reveal button |
| `multiline` | |
| `input-type` | Slint's `InputType` (e.g. `number`): picks the keyboard layout |
| `accepted()`, `edited(text)` | |
| `grab-focus()` | start editing (a popup with one field calls it in `init`) |

In a form use `FormField`: the same with a `label` above it; the placeholder is then only an example.

With keys, a text field is first *selected* (a ring); OK or typing starts editing, Back stops it. When the
on-screen keyboard comes up, the field moves above it by itself.

## Tappable

Makes anything a target that works by touch and keys. Use it instead of a `TouchArea`.

| Property | |
|---|---|
| `label` | accessible name (required) |
| `radius` | for the focus ring and pressed overlay |
| `inner` | draw the ring inside (when the element touches a clipping edge) |
| `lift` | scale on TV focus |
| `pressed` (out), `inverse` (out) | to draw your own pressed/focused state |
| `clicked()` | |
