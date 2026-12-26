# Talks to a running taunus-accountsd (no accounts needed): state, a reply with a rid, an error
# reply.
#   ruby -Ilib test/accountsd_smoke.rb
require "taunus"
require "timeout"

def check(condition, what)
  raise "failed: #{what}" unless condition
end

acc = Taunus::Accountsd::Client.new
states = Queue.new
changed = Queue.new
acc.on_state { |s| states << s }
acc.on_events_changed { |e| changed << e }
acc.start

first = Timeout.timeout(5) { states.pop }
check(first.accounts.is_a?(Array) && [true, false].include?(first.syncing), "state on connecting")

state = acc.get_state
check(state.accounts == first.accounts, "get_state answers with the state")

list = acc.list_events(Taunus::Accountsd::TimeRange.new(from: 0, to: 4_000_000_000_000))
check(list.events.is_a?(Array), "list_events answers with a list")

begin
  acc.add_account(Taunus::Accountsd::NewAccount.new(kind: "nonsense", name: "x"), timeout: 10)
  raise "failed: a nonsense account was added"
rescue Taunus::ApiError => e
  check(!e.message.empty?, "the error says why")
end

acc.cancel_login
acc.forget_conversation
acc.sync
check(acc.get_state.accounts.empty?, "still no accounts")
acc.close
puts "ok"
