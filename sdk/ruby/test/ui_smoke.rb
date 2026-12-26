# Taunus::UI against libtaunus_ui (the PC build, `cargo build --release -p taunus-ui`), in shot
# mode: no window is shown. Checks values, structs, enums, live models (both ways), functions,
# callbacks and errors.
#   ruby -Ilib test/ui_smoke.rb
require "stringio"
require "tmpdir"
ENV["TAUNUS_SHOT"] ||= File.join(Dir.tmpdir, "taunus-ui-smoke.png")
require_relative "../lib/taunus/ui"

UI = Taunus::UI

def check(condition, what)
  raise "failed: #{what}" unless condition
end

def fails(what, error = UI::Error)
  yield
  raise "failed: #{what} did not raise"
rescue error
  nil
end

ui = UI.load(File.join(__dir__, "ui/probe.slint"), app_id: "org.taunus.UiSmoke")
store = ui.global(:Store)

# properties
ui.count = 3
ui.count += 1
check ui.count == 4, "int property"
ui.tint = "#ff000080"
check ui.tint == "#ff000080", "colour property"
ui.one = { title: "a", done: true, mood: :very_busy }
check ui.one == { title: "a", done: true, mood: "very-busy" }, "struct with enum: #{ui.one}"
ui.one = { title: "b" }
check ui.one[:done] == false, "missing struct field gets its default"

# errors
fails("a string for an int") { ui.count = "x" }
fails("an unknown struct field") { ui.one = { nope: 1 } }
fails("an unknown name", NoMethodError) { ui.nothing_here }
fails("an unknown global") { ui.global(:Nope) }

# functions and callbacks
check ui.twice(21) == 42, "public function"
ui.on_greet { |name| "hi #{name}" }
check ui.greet("ruby") == "hi ruby", "callback with argument and result"
ui.on_greet { raise "boom" }
old = $stderr
$stderr = StringIO.new
r = ui.greet("x")
err = $stderr.string
$stderr = old
check r == "" && err.include?("boom"), "an exception in a handler is reported, the default returned"

# live model
m = UI::ListModel.new([{ title: "one" }])
store.items = m
m << { title: "two", mood: :calm }
check store.done_count == 2, "the UI sees a pushed row"
# -1 means "every row" to the library, so it must not get there as an index
fails("reading row -1") { m[-1] }
fails("removing row -1") { m.delete_at(-1) }
check m.length == 2, "a refused removal keeps the rows"
check ui.title_of(1) == "two", "row read by the UI"
m[0] = { title: "uno" }
check ui.title_of(0) == "uno", "a changed row"
ui.toggle(1)
check m[1][:done] == true, "an edit made by the UI lands in the model"
check store.items.id == m.id, "reading the property gives the same model"
fails("a row of the wrong type") { m << { title: 1 } }
check m.delete_at(0) == { title: "uno", done: false, mood: "calm" }, "removed row"
check m.length == 1, "length after removing"

# a callback with a struct argument, called by the UI
store.items = [{ title: "a" }, { title: "b", done: true }]
store.on_picked { |i, item| "#{i}:#{item[:title]}:#{item[:done]}" }
ui.pick(1)
check store.last == "1:b:true", "struct argument: #{store.last}"

check UI.language.is_a?(String), "language"
check UI.tv? == (ENV["TAUNUS_FORM_FACTOR"] == "tv"), "form factor"
puts "ui smoke: ok"
