# Talks to a running taunus-clockd: saves an alarm, runs the timer and stopwatch, checks the state
# it gets back. Exit code 0: every step saw the state it expected.   ruby -Ilib test/clockd_smoke.rb
require "taunus"
require "timeout"

clock = Taunus::Clockd::Client.new
states = Queue.new
clock.on_state { |s| states << s }
clock.on_disconnect { |e| warn "disconnected: #{e&.message}" }
clock.start

def check(condition, what)
  raise "failed: #{what}" unless condition
end

def next_state(states, what)
  Timeout.timeout(5) { states.pop }
rescue Timeout::Error
  raise "no state after: #{what}"
end

next_state(states, "connect")

weekdays = [true, true, true, true, true, false, false]
alarm = { hour: 6, minute: 30, label: "Wake up", on: true, days: weekdays }
clock.save_alarm(Taunus::Clockd::Alarm.new(**alarm))
s = next_state(states, "save_alarm")
check(s.clock.alarms.size == 1 && s.clock.alarms[0].label == "Wake up", "alarm kept")
check(s.clock.alarms[0].id != 0 && s.clock.alarms[0].days[4], "alarm id and days")
id = s.clock.alarms[0].id

clock.start_timer(60_000)
s = next_state(states, "start_timer")
check(s.clock.timer && s.clock.timer.end_ms && s.clock.timer.total_ms == 60_000, "timer running")

clock.pause_timer
check(next_state(states, "pause_timer").clock.timer.end_ms.nil?, "timer paused")

clock.cancel_timer
check(next_state(states, "cancel_timer").clock.timer.nil?, "timer cancelled")

clock.start_stopwatch
check(next_state(states, "start_stopwatch").clock.stopwatch.since_ms, "stopwatch running")
clock.reset_stopwatch
check(next_state(states, "reset_stopwatch").clock.stopwatch.since_ms.nil?, "stopwatch reset")

clock.delete_alarm(id)
check(next_state(states, "delete_alarm").clock.alarms.empty?, "alarm deleted")

clock.close
puts "ok"
