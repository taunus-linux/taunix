# The services that are not run here (voice, the shell, the passcode proof): each against a
# stand-in server that speaks the same protocol, so the generated clients are checked against the
# wire format.
#   ruby -Ilib test/services_smoke.rb
require "taunus"
require "tmpdir"
require "timeout"

def check(condition, what)
  raise "failed: #{what}" unless condition
end

Dir.mktmpdir("tsv") do |dir|
  ENV["XDG_RUNTIME_DIR"] = dir

  # voice: the server sends events as JSON lines and reads requests
  voice_got = Queue.new
  voice = UNIXServer.new(File.join(dir, "taunus-voice.sock"))
  Thread.new do
    s = voice.accept
    s.puts('{"voice":"listening"}')
    s.puts('{"heard":"what time is it"}')
    s.puts('{"answer":"Half past six."}')
    s.puts('{"error":"offline"}')
    while (line = s.gets)
      voice_got << line.strip
    end
  end
  v = Taunus::Voice::Client.new
  seen = Queue.new
  v.on_voice { |e| seen << [:voice, e.voice] }
  v.on_heard { |e| seen << [:heard, e.heard] }
  v.on_answer { |e| seen << [:answer, e.answer] }
  v.on_error { |e| seen << [:error, e.error] }
  v.start
  got = 4.times.map { Timeout.timeout(5) { seen.pop } }
  expected = [[:voice, "listening"], [:heard, "what time is it"], [:answer, "Half past six."],
              [:error, "offline"]]
  check(got == expected, "voice events")
  v.llm_ready
  v.cancel
  v.feed("/tmp/a.raw")
  lines = 3.times.map { Timeout.timeout(5) { voice_got.pop } }
  expected = ['{"llm":"ready"}', '{"cancel":true}', '{"feed":"/tmp/a.raw"}']
  check(lines == expected, "voice requests: #{lines}")
  v.close

  # the shell and the passcode proof: one line of text per connection
  serve = lambda do |name, answer|
    server = UNIXServer.new(File.join(dir, name))
    lines = Queue.new
    Thread.new do
      loop do
        c = server.accept
        lines << c.read.strip
        c.write(answer) unless answer.empty?
        c.close
      end
    end
    lines
  end
  shell_lines = serve.call("taunus-shell.sock", "pong")
  shell = Taunus::Shell::Client.new
  check(shell.ping == "pong", "ping answers")
  shell.open_app("org.taunus.Hello")
  shell.open_settings("wifi")
  shell.go_home
  shell.show_recents
  shell.go_back
  sent = 6.times.map { Timeout.timeout(5) { shell_lines.pop } }
  expected = ["ping", "open org.taunus.Hello", "settings wifi", "home", "recents", "back"]
  check(sent == expected, "shell lines: #{sent}")
  begin
    shell.open_app("a\nlock")
    raise "failed: a line break got through"
  rescue ArgumentError
    nil
  end

  auth_lines = serve.call("taunus-auth.sock", "taunus-auth-v1.1000.test.00.1.2.ff")
  token = Taunus::Auth::Client.new.request_proof("test", "ab" * 16)
  check(token.start_with?("taunus-auth-v1."), "auth token")
  check(Timeout.timeout(5) { auth_lines.pop } == "test #{"ab" * 16}", "auth line")
end
puts "ok"
