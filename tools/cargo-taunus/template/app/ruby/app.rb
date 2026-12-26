# {title} ({app_id}): a Taunus app in Ruby. The window is ui/app.slint, drawn with the Taunus design
# system exactly as a Rust app's; its texts are in lang/. Properties, callbacks and functions read
# like Ruby.
require "taunus/ui"

app = Taunus::UI.load(File.join(__dir__, "ui/app.slint"),
                      app_id: "{app_id}", lang: File.join(__dir__, "lang"))
state = app.global(:{pascal})
state.on_greet { state.count += 1 }
app.run
