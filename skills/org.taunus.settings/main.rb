# Settings (org.taunus.settings): read and change the device's settings. What may be changed, and to
# what, is checked by taunus-skillsd (permission "settings").
require "taunus/skill"

Taunus::Skill.tool "get" do |_args, host|
  host.settings
end

Taunus::Skill.tool "set" do |args, host|
  changes = args.compact
  raise ArgumentError, "no setting to change" if changes.empty?

  # "from 7 to 22" means: on that schedule
  has_times = changes.key?("aod_from") || changes.key?("aod_until")
  changes["aod_schedule"] = true if has_times && !changes.key?("aod_schedule")

  changed = {}
  failed = {}
  later = nil
  # Wi-Fi last: everything else is done before it goes
  changes.sort_by { |name, _| name == "wifi" ? 1 : 0 }.each do |name, value|
    reply = host.change_setting(name, value)
    changed[name] = value
    later = "Wi-Fi goes off in #{reply["in_seconds"]} seconds." if reply["in_seconds"]
  rescue Taunus::Skill::HostError => e
    failed[name] = e.message
  end
  raise failed.values.join("; ") if changed.empty?

  { changed: changed, failed: (failed unless failed.empty?), note: later }.compact
end

Taunus::Skill.run
