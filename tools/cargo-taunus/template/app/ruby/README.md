# {title}

A Taunus app in Ruby ({app_id}). The window is `ui/app.slint`, written with the Taunus design system
(`@taunus/index.slint`) like any Rust app; `libtaunus_ui` compiles it when the app starts and sets
it up exactly as `taunus-app` does for Rust (wallpaper colours, remote and keyboard focus, on-screen
keyboard, translations), so it looks and behaves the same. The texts are in `lang/` (`en.json`, plus
one file per language).

## Run

    ./run.sh                        # on the PC: the SDK at {sdk_ruby_lib}
    TAUNUS_SHOT=shot.png ./run.sh   # draw the window once into a PNG instead of showing it

On the device Ruby, the SDK and libtaunus_ui are part of the system: push the folder with `tdt push`
and run
`ruby app.rb`.

## The API

    app = Taunus::UI.load("ui/app.slint", app_id: "...", lang: "lang")
    app.title                       # a property of the window; app.title = "x" sets it
    g = app.global(:Name)           # an exported global
    g.on_clicked { |arg| ... }      # a callback (the block's result is the callback's)
    g.some_function(1, 2)           # a public function or a callback
    rows = Taunus::UI::ListModel.new([{ title: "a" }]); g.items = rows; rows << { title: "b" }
    Taunus::UI.every(1) { ... }; Taunus::UI.after(0.5) { ... }   # timers on the UI thread
    Thread.new { ...; Taunus::UI.later { g.text = "done" } }     # back to the UI thread
