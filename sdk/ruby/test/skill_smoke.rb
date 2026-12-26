# Taunus::Skill against stand-in pipes: tool calls are answered, and a line that is not JSON is
# reported on stderr and does not stop the skill.
#   ruby -Ilib test/skill_smoke.rb
require "taunus/skill"
require "stringio"

def check(condition, what)
  raise "failed: #{what}" unless condition
end

Taunus::Skill.tool("echo") { |args, _host| args["text"] }

call = { jsonrpc: "2.0", id: 1, method: "tools/call",
         params: { name: "echo", arguments: { text: "hi" } } }
input = StringIO.new("not json\n#{JSON.generate(call)}\n")
output = StringIO.new
old = $stderr
$stderr = StringIO.new
begin
  Taunus::Skill.run(input: input, output: output)
  err = $stderr.string
ensure
  $stderr = old
end

check(err.include?("not a JSON line"), "the bad line is reported: #{err.inspect}")
replies = output.string.lines.map { |line| JSON.parse(line) }
check(replies.size == 1, "one reply: #{replies}")
check(replies[0].dig("result", "content", 0, "text") == "hi", "the call after it is answered")
puts "skill smoke: ok"
