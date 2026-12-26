# Weather (org.taunus.weather): Open-Meteo's geocoding and forecast, no key needed.
require "taunus/skill"
require "uri"

# WMO weather codes in words
CODES = {
  0 => "clear", 1 => "mainly clear", 2 => "partly cloudy", 3 => "overcast", 45 => "fog",
  48 => "freezing fog", 51 => "light drizzle", 53 => "drizzle", 55 => "heavy drizzle",
  56 => "freezing drizzle", 57 => "freezing drizzle", 61 => "light rain", 63 => "rain",
  65 => "heavy rain", 66 => "freezing rain", 67 => "freezing rain", 71 => "light snow",
  73 => "snow", 75 => "heavy snow", 77 => "snow grains", 80 => "light showers", 81 => "showers",
  82 => "heavy showers", 85 => "snow showers", 86 => "heavy snow showers", 95 => "thunderstorm",
  96 => "thunderstorm with hail", 99 => "thunderstorm with heavy hail"
}.freeze

# The first hit for the name; a ", country" behind it is not searched for.
def place(host, name)
  town = name.split(",").first.to_s.strip
  raise ArgumentError, "no place called #{name}" if town.empty?

  query = URI.encode_www_form(name: town, count: 1, language: "en", format: "json")
  url = "https://geocoding-api.open-meteo.com/v1/search?#{query}"
  hit = host.fetch_json(url)["results"]&.first
  raise ArgumentError, "no place called #{name}" unless hit

  hit
end

# Without a place: where the device is (Settings › Location); never a guess.
def here(host)
  loc = host.location
  unless loc
    raise "No location is set. Choose one in Settings › Location, or ask for a named place."
  end

  { "latitude" => loc["lat"], "longitude" => loc["lon"], "name" => loc["name"] }
end

def forecast_url(spot, days)
  query = URI.encode_www_form(
    latitude: spot["latitude"], longitude: spot["longitude"], timezone: "auto", forecast_days: days,
    current: "temperature_2m,apparent_temperature,weather_code,wind_speed_10m",
    daily: "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max"
  )
  "https://api.open-meteo.com/v1/forecast?#{query}"
end

def current_weather(now)
  { temperature: now["temperature_2m"], feels_like: now["apparent_temperature"],
    sky: CODES[now["weather_code"]], wind: now["wind_speed_10m"] }
end

# Open-Meteo answers with one array per value; the model gets one entry per day.
def daily_weather(daily)
  daily["time"].each_index.map do |i|
    { date: daily["time"][i], sky: CODES[daily["weather_code"][i]],
      max: daily["temperature_2m_max"][i], min: daily["temperature_2m_min"][i],
      precipitation_chance: daily["precipitation_probability_max"][i] }
  end
end

Taunus::Skill.tool "forecast" do |args, host|
  name = args["place"].to_s.strip
  days = (args["days"] || 3).to_i.clamp(1, 7)
  spot = name.empty? ? here(host) : place(host, name)
  weather = host.fetch_json(forecast_url(spot, days))
  {
    place: [spot["name"], spot["admin1"], spot["country"]].compact.uniq.join(", "),
    now: current_weather(weather["current"]),
    days: daily_weather(weather["daily"])
  }
end

Taunus::Skill.run
