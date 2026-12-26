# frozen_string_literal: true

# Taunus::Skill: a skill for the assistant (docs/SKILLS.md). Written by hand, not generated.
#
#   require "taunus/skill"
#
#   Taunus::Skill.tool "forecast" do |args, host|
#     host.fetch_json("https://api.open-meteo.com/v1/forecast" \
#                     "?latitude=52.5&longitude=13.4&current=temperature_2m")
#   end
#   Taunus::Skill.run
#
# The tools' descriptions and input schemas are in skill.json (the model reads them from there); a
# tool gets its arguments as a Hash and returns a Hash, Array or String (the model's tool result),
# or raises (the model is told the error). The skill runs in a sandbox without network, files or
# devices: what its permissions allow goes through `host`, the connection to taunus-skillsd. The
# protocol is MCP's (JSON-RPC 2.0, one message per line).
require "json"

module Taunus
  module Skill
    # A request skillsd refused or could not do.
    class HostError < StandardError; end

    # What the skill may ask for; each needs its permission in skill.json.
    class Host
      def initialize(input, output)
        @in = input
        @out = output
        @next = 0
      end

      # net: {status:, content_type:, body:, location:}; only https:// URLs of the hosts in
      # skill.json, no redirects followed (a 3xx comes back with its location).
      def fetch(url, method: "GET", body: nil, content_type: nil)
        params = { url: url, method: method }
        params[:body] = body if body
        params[:content_type] = content_type if content_type
        request("taunus/fetch", params)
      end

      # net: the body of a 2xx answer, parsed as JSON.
      def fetch_json(url)
        r = fetch(url)
        raise HostError, "#{url}: HTTP #{r["status"]}" unless (200..299).cover?(r["status"])

        JSON.parse(r["body"])
      end

      # calendar: the events from `from` to `to` (Time; at most 62 days).
      def calendar_events(from:, to:)
        range = { from_ms: (from.to_f * 1000).to_i, to_ms: (to.to_f * 1000).to_i }
        request("taunus/calendar.events", range)["events"]
      end

      # clock: start the timer.
      def start_timer(seconds)
        request("taunus/timer.start", { ms: (seconds * 1000).to_i })
      end

      # location: where the device is, {"lat" => .., "lon" => .., "name" => ..}
      # (Settings › Location); nil when the user has not chosen one.
      def location
        request("taunus/location.get", {})
      rescue HostError => e
        raise unless e.message.to_s.start_with?("No location is set")

        nil
      end

      # settings: the current values, {"wifi" => true, "text_size" => "default", ...}.
      def settings
        request("taunus/settings.get", {})
      end

      # settings: change one of them. {"in_seconds" => n} when it takes effect later.
      def change_setting(name, value)
        request("taunus/settings.set", { name: name, value: value })
      end

      # power: ask the user, on the screen, to restart (:restart) or turn off (:power_off) the
      # device. Returns once the question is up; it happens only if they tap Yes.
      def ask_power(action)
        request("taunus/power.ask", { action: action.to_s })
      end

      # storage: a folder of the skill's own, kept between runs.
      def storage
        raise HostError, "no storage permission" unless File.directory?("/data")

        "/data"
      end

      private

      def request(method, params)
        @next += 1
        id = "h#{@next}"
        message = { jsonrpc: "2.0", id: id, method: method, params: params }
        @out.puts(JSON.generate(message))
        while (line = @in.gets)
          msg = JSON.parse(line)
          next unless msg["id"] == id

          raise HostError, msg.dig("error", "message") if msg["error"]

          return msg["result"]
        end
        raise HostError, "skillsd went away"
      end
    end

    @tools = {}

    # A tool named as in skill.json.
    def self.tool(name, &block)
      @tools[name.to_s] = block
    end

    # Answer skillsd until it closes stdin.
    def self.run(input: $stdin, output: $stdout)
      output.sync = true
      host = Host.new(input, output)
      while (line = input.gets)
        msg = begin
          JSON.parse(line)
        rescue JSON::ParserError => e
          # stderr: stdout is the protocol
          warn "taunus-skill: not a JSON line: #{e.message}"
          next
        end
        result = handle(msg, host)
        next if msg["id"].nil? || result.nil?

        output.puts(JSON.generate({ jsonrpc: "2.0", id: msg["id"] }.merge(result)))
      end
    end

    def self.handle(msg, host)
      case msg["method"]
      when "initialize"
        version = msg.dig("params", "protocolVersion") || "2025-06-18"
        info = { name: "taunus-skill", version: "1" }
        { result: { protocolVersion: version, capabilities: { tools: {} }, serverInfo: info } }
      when "tools/list"
        { result: { tools: @tools.keys.map { |n| { name: n, inputSchema: { type: "object" } } } } }
      when "tools/call"
        { result: call(msg.dig("params", "name"), msg.dig("params", "arguments") || {}, host) }
      when nil, /\Anotifications\//
        nil
      else
        { error: { code: -32601, message: "unknown method #{msg["method"]}" } }
      end
    end

    def self.call(name, args, host)
      block = @tools[name]
      return { content: [{ type: "text", text: "no tool #{name}" }], isError: true } unless block

      value = block.call(args, host)
      text = value.is_a?(String) ? value : JSON.generate(value)
      out = { content: [{ type: "text", text: text }], isError: false }
      out[:structuredContent] = value if value.is_a?(Hash)
      out
    rescue StandardError => e
      { content: [{ type: "text", text: e.message }], isError: true }
    end
  end
end
