# Weather (org.taunus.weather): Open-Meteo's geocoding and forecast, no key needed.
require "taunus/skill"
require "uri"

# WMO weather codes in words
CODES = {
  0 => "clear", 1 => "mainly clear", 2 => "partly cloudy", 3 => "overcast", 45 => "fog", 48 => "freezing fog",
  51 => "light drizzle", 53 => "drizzle", 55 => "heavy drizzle", 56 => "freezing drizzle", 57 => "freezing drizzle",
  61 => "light rain", 63 => "rain", 65 => "heavy rain", 66 => "freezing rain", 67 => "freezing rain",
  71 => "light snow", 73 => "snow", 75 => "heavy snow", 77 => "snow grains", 80 => "light showers", 81 => "showers",
  82 => "heavy showers", 85 => "snow showers", 86 => "heavy snow showers", 95 => "thunderstorm",
  96 => "thunderstorm with hail", 99 => "thunderstorm with heavy hail"
}.freeze

def place(host, name)
  q = URI.encode_www_form(name: name.split(",").first.strip, count: 1, language: "en", format: "json")
  hit = host.fetch_json("https://geocoding-api.open-meteo.com/v1/search?#{q}")["results"]&.first
  raise ArgumentError, "no place called #{name}" unless hit

  hit
end

# Without a place: where the device is (Settings › Location); never a guess.
def here(host)
  loc = host.location
  raise "No location is set. Choose one in Settings › Location, or ask for a named place." unless loc

  { "latitude" => loc["lat"], "longitude" => loc["lon"], "name" => loc["name"] }
end

Taunus::Skill.tool "forecast" do |args, host|
  name = args["place"].to_s.strip
  days = (args["days"] || 3).to_i.clamp(1, 7)
  p = name.empty? ? here(host) : place(host, name)
  q = URI.encode_www_form(
    latitude: p["latitude"], longitude: p["longitude"], timezone: "auto", forecast_days: days,
    current: "temperature_2m,apparent_temperature,weather_code,wind_speed_10m",
    daily: "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"
  )
  w = host.fetch_json("https://api.open-meteo.com/v1/forecast?#{q}")
  c = w["current"]
  d = w["daily"]
  {
    place: [p["name"], p["admin1"], p["country"]].compact.uniq.join(", "),
    now: { temperature: c["temperature_2m"], feels_like: c["apparent_temperature"], sky: CODES[c["weather_code"]],
           wind: c["wind_speed_10m"] },
    days: d["time"].each_index.map do |i|
      { date: d["time"][i], sky: CODES[d["weather_code"][i]], max: d["temperature_2m_max"][i],
        min: d["temperature_2m_min"][i], precipitation_chance: d["precipitation_probability_max"][i] }
    end
  }
end

Taunus::Skill.run
