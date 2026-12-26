# {title} ({app_id}): a skill for the assistant. {description}
# The tools are described in skill.json (the model reads them there); a tool gets its arguments as a
# Hash and returns a Hash, an Array or a String. `host` reaches what skill.json's permissions allow
# (host.fetch, ...).
require "taunus/skill"

Taunus::Skill.tool "{fn_name}" do |args, _host|
  who = args["who"] or raise ArgumentError, "\"who\" is missing"
  { greeting: "Hello, #{who}!" }
end

Taunus::Skill.run
