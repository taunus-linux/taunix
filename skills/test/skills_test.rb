# The skills' tools against a fake host (no sandbox, no network). Plain Ruby, run from the repo
# root:
#   ruby -I sdk/ruby/lib skills/test/skills_test.rb
# Not inside a skill's folder: every file there is signed and shipped.
require "stringio"
require "taunus/skill"

# Loading a skill registers its tools; with empty input its `run` returns at once.
$stdin = StringIO.new
Dir[File.join(__dir__, "..", "org.taunus.*", "main.rb")].sort.each { |f| load f }
$stdin = STDIN

# Records what a skill asks for; answers from what the test prepared.
class FakeHost
  attr_reader :calls

  def initialize(answers = {})
    @answers = answers
    @calls = []
  end

  def method_missing(name, *args)
    return super unless @answers.key?(name)

    @calls << [name, *args]
    answer = @answers[name]
    answer.respond_to?(:call) ? answer.call(*args) : answer
  end

  def respond_to_missing?(name, private_only = false)
    @answers.key?(name) || super
  end
end

def check(what, got, want)
  raise "#{what}: got #{got.inspect}, want #{want.inspect}" unless got == want
end

def call(tool, args, host)
  result = Taunus::Skill.call(tool, args, host)
  [result[:content][0][:text], result[:isError]]
end

# power: only asks
host = FakeHost.new(ask_power: nil)
text, failed = call("off", {}, host)
check("off asks", host.calls, [[:ask_power, :power_off]])
check("off does not claim success", [text.include?("Do not say it is done"), failed], [true, false])
host = FakeHost.new(ask_power: nil)
call("restart", {}, host)
check("restart asks", host.calls, [[:ask_power, :restart]])

# settings: a time implies the schedule, Wi-Fi goes last, partial failures are named
host = FakeHost.new(change_setting: lambda { |name, _|
  raise Taunus::Skill::HostError, "bad font" if name == "font"

  name == "wifi" ? { "in_seconds" => 8 } : {}
})
text, = call("set", { "wifi" => false, "aod_from" => "07:00", "font" => "x" }, host)
check("wifi last", host.calls.last[1], "wifi")
check("schedule implied", host.calls.map { |c| c[1] }.include?("aod_schedule"), true)
check("set result", JSON.parse(text),
      "changed" => { "aod_from" => "07:00", "aod_schedule" => true, "wifi" => false },
      "failed" => { "font" => "bad font" }, "note" => "Wi-Fi goes off in 8 seconds.")
check("nothing to set", call("set", {}, FakeHost.new), ["no setting to change", true])

# weather
forecast = {
  "current" => { "temperature_2m" => 4, "apparent_temperature" => 1, "weather_code" => 77,
                 "wind_speed_10m" => 9 },
  "daily" => { "time" => ["2026-12-25"], "weather_code" => [3], "temperature_2m_max" => [5],
               "temperature_2m_min" => [0], "precipitation_probability_max" => [40] }
}
host = FakeHost.new(fetch_json: lambda { |url|
  next forecast unless url.include?("geocoding")

  { "results" => [{ "latitude" => 52.5, "longitude" => 13.4, "name" => "Berlin",
                    "admin1" => "Berlin", "country" => "Germany" }] }
})
text, = call("forecast", { "place" => "Berlin, Germany", "days" => 99 }, host)
check("only the town is searched", host.calls[0][1].include?("name=Berlin&"), true)
check("days clamped", host.calls[1][1].include?("forecast_days=7&"), true)
check("forecast", JSON.parse(text),
      "place" => "Berlin, Germany",
      "now" => { "temperature" => 4, "feels_like" => 1, "sky" => "snow grains", "wind" => 9 },
      "days" => [{ "date" => "2026-12-25", "sky" => "overcast", "max" => 5, "min" => 0,
                   "precipitation_chance" => 40 }])

# regression: a place that is only commas used to fail with "undefined method 'strip' for nil"
host = FakeHost.new(fetch_json: {})
check("comma place", call("forecast", { "place" => "," }, host), ["no place called ,", true])
check("comma place fetches nothing", host.calls, [])

puts "skills: ok"
