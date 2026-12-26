# The real event loop (opens a window on the PC for about a second): timers, `later` from a Ruby
# thread, and other Ruby threads running while the loop does.
#   ruby -Ilib test/ui_loop.rb
require_relative "../lib/taunus/ui"

ui = Taunus::UI.load(File.join(__dir__, "ui/probe.slint"), app_id: "org.taunus.UiLoop")
ticks = 0
spins = 0
every = Taunus::UI.every(0.05) { ticks += 1 }
Thread.new do
  sleep 0.3
  Taunus::UI.later { ui.count = 7 }
end
spinner = Thread.new { loop { spins += 1; sleep 0.01 } }
Taunus::UI.after(1.0) do
  every.stop
  Taunus::UI.quit
end
ui.run
spinner.kill
raise "timer ticks: #{ticks}" unless ticks.between?(10, 25)
raise "later did not run" unless ui.count == 7
raise "other threads were blocked (#{spins})" unless spins > 30
puts "ui loop: ok (#{ticks} ticks, #{spins} spins)"
