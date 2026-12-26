# {title} ({app_id}): a Taunus service. Clients connect to $XDG_RUNTIME_DIR/{socket} and exchange
# one JSON object per line: requests in, answers and state out. Standard library only.
require "json"
require "socket"

SOCKET = File.join(ENV.fetch("XDG_RUNTIME_DIR", "/tmp"), "{socket}")

# One lock for the state and for writing, so lines never mix.
@lock = Mutex.new
@greeted = 0
@clients = []

def state = { state: { greeted: @greeted } }

def send_line(io, value) = io.write("#{JSON.generate(value)}\n")

# One request; changes to the state go to every client.
def answer(req)
  who = req["hello"] if req.is_a?(Hash)
  if who.is_a?(String)
    @greeted += 1
    # clients that went away are dropped
    @clients.select! do |c|
      send_line(c, state)
      true
    rescue IOError, SystemCallError
      false
    end
    return { greeting: "Hello, #{who}!" }
  end
  { error: "unknown request" }
end

def client(io)
  @lock.synchronize do
    send_line(io, state)
    @clients << io
  end
  while (line = io.gets)
    @lock.synchronize do
      reply = begin
        answer(JSON.parse(line))
      rescue JSON::ParserError => e
        { error: "not JSON: #{e.message}" }
      end
      send_line(io, reply)
    end
  end
rescue Errno::ECONNRESET, Errno::EPIPE
  # the client went away
rescue IOError, SystemCallError => e
  warn "{name}: a client: #{e.message}"
ensure
  @lock.synchronize { @clients.delete(io) }
  io.close unless io.closed?
end

File.unlink(SOCKET) if File.exist?(SOCKET)
server = UNIXServer.new(SOCKET)
# only programs of the same user may connect
File.chmod(0o600, SOCKET)
warn "{name}: listening on #{SOCKET}"
loop { Thread.new(server.accept) { |io| client(io) } }
