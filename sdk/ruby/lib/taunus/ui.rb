# Taunus windows in Ruby: the app's .slint file, run by libtaunus_ui exactly as a Rust app's window
# is run (the design system, wallpaper colours, keys and remote, on-screen keyboard, translations).
# Properties, callbacks and functions of the window and its globals read like Ruby:
# `ui.count += 1`, `ui.on_greet { ... }`, `ui.reset(3)`.
#
#   app = Taunus::UI.load("ui/app.slint", app_id: "org.example.Hello", lang: "lang")
#   hello = app.global(:Hello)
#   hello.on_greet { hello.count += 1 }
#   app.run
require_relative "ui/native"
require_relative "ui/model"

module Taunus
  module UI
    # Ruby values -> what crosses the library (JSON): models by id, symbols as enum names,
    # structs as Hashes.
    def self.to_wire(v)
      case v
      when ListModel then v.to_wire
      when Hash then v.to_h { |k, x| [k.to_s, to_wire(x)] }
      when Array then v.map { |x| to_wire(x) }
      when Symbol then v.to_s
      when Struct then to_wire(v.to_h)
      else v
      end
    end

    # And back: `{"$model": id}` becomes the ListModel, Hash keys become symbols with underscores.
    def self.from_wire(v)
      case v
      when Hash
        return ListModel.from_wire(v["$model"]) if v.size == 1 && v.key?("$model")
        v.to_h { |k, x| [k.tr("-", "_").to_sym, from_wire(x)] }
      when Array then v.map { |x| from_wire(x) }
      else v
      end
    end

    # The properties, callbacks and functions of the window or of one global.
    class Scope
      def initialize(handle, global, names)
        @h = handle
        @g = global
        dash = ->(list) { (list || []).to_h { |n| [n.tr("-", "_"), n] } }
        @props = dash.(names["properties"])
        @callbacks = dash.(names["callbacks"])
        @functions = dash.(names["functions"])
      end

      def [](name) = get(name)
      def []=(name, value)
        set(name, value)
      end

      def get(name) = UI.from_wire(Native.json(Native.tui_get(@h, @g, slint(name))))

      def set(name, value)
        Native.check(Native.tui_set(@h, @g, slint(name), JSON.generate(UI.to_wire(value))))
        value
      end

      # The block runs when the UI invokes callback `name`; its result is the callback's.
      def on(name, &block)
        raise ArgumentError, "a block is needed" unless block
        Native.install
        Native.check(Native.tui_on(@h, @g, slint(name), Native.handler(&block)))
        self
      end

      # Invoke a callback or a public function.
      def call(name, *args)
        json = JSON.generate(UI.to_wire(args))
        UI.from_wire(Native.json(Native.tui_call(@h, @g, slint(name), json)))
      end

      def method_missing(m, *args, &block)
        n = m.to_s
        if n.start_with?("on_") && @callbacks.key?(n[3..]) then on(n[3..], &block)
        elsif n.end_with?("=") && @props.key?(n[..-2]) then set(n[..-2], args.first)
        elsif @props.key?(n) && args.empty? then get(n)
        elsif @functions.key?(n) || @callbacks.key?(n) then call(n, *args)
        else super
        end
      end

      def respond_to_missing?(m, priv = false)
        n = m.to_s.delete_suffix("=")
        @props.key?(n) || @functions.key?(n) || @callbacks.key?(n) ||
          (n.start_with?("on_") && @callbacks.key?(n[3..])) || super
      end

      private

      def slint(name) = name.to_s.tr("_", "-")
    end

    # One window of the app.
    class Window < Scope
      # `component`: the exported window to use (else the file's last one); `lang`: the app's
      # translations folder.
      def initialize(path, app_id:, component: nil, lang: nil)
        Native.install
        translations = lang && File.expand_path(lang)
        file = File.expand_path(path)
        h = Native.check(Native.tui_load(file, Native.str(component), translations, app_id))
        @names = Native.json(Native.tui_describe(h))
        super(h, nil, @names)
        @globals = {}
      end

      def global(name)
        n = name.to_s
        globals = @names["globals"]
        names = globals[n] or raise Error, "no global #{n} (#{globals.keys.join(', ')})"
        @globals[n] ||= Scope.new(@h, n, names)
      end

      def show = tap { Native.check(Native.tui_show(@h)) }
      def hide = tap { Native.check(Native.tui_hide(@h)) }

      # Show and run until the window closes.
      def run
        show
        UI.run
      end
    end

    def self.load(path, **opts) = Window.new(path, **opts)

    # The event loop, until the last window closes or UI.quit.
    def self.run = Native.check(Native.tui_run)
    def self.quit = Native.tui_quit

    # A timer on the UI thread; `stop` it. `repeat: false` fires once.
    class Timer
      def initialize(seconds, repeat: true, &block)
        @handler = Native.handler(&block)
        Native.install
        @id = Native.tui_timer((seconds * 1000).round, repeat ? 1 : 0, @handler)
      end

      def stop
        Native.tui_timer_stop(@id)
        Native.forget(@handler)
      end
    end

    def self.every(seconds, &) = Timer.new(seconds, &)
    def self.after(seconds, &) = Timer.new(seconds, repeat: false, &)

    # From any thread: run the block on the UI thread (where the UI may be touched).
    def self.later(&block)
      Native.install
      id = nil
      id = Native.handler do
        Native.forget(id)
        block.call
      end
      Native.check(Native.tui_later(id))
    end

    # The system's language ("de"), for texts the program makes itself.
    def self.language = Native.take(Native.tui_language)
    def self.tv? = Native.tui_is_tv == 1
  end
end
