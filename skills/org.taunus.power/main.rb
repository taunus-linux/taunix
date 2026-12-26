# Power (org.taunus.power): restart or turn off the device. taunus-skillsd only puts the question on
# the screen; the user's tap decides.
require "taunus/skill"

ASKED = "A question is on the screen. It only happens if the user taps Yes there; tell them so. " \
        "Do not say it is done."

Taunus::Skill.tool "restart" do |_args, host|
  host.ask_power(:restart)
  ASKED
end

Taunus::Skill.tool "off" do |_args, host|
  host.ask_power(:power_off)
  ASKED
end

Taunus::Skill.run
