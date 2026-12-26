# libtaunus_ui through Fiddle: the C functions, the one dispatch closure and the error check. Not
# the public API (that is Taunus::UI); calls release Ruby's lock, so other threads run while the
# event loop does.
require "fiddle"
require "json"

module Taunus
  module UI
    class Error < StandardError; end

    module Native
      HERE = File.expand_path(__dir__)
      # the targets of a checkout's PC build
      CHECKOUT_BUILD = File.join(HERE, "../../../../../work/cargo-target/ui")
      PLACES = [
        ENV["TAUNUS_UI_LIB"],
        "/usr/lib/libtaunus_ui.so",
        # a checkout: `cargo build --release -p taunus-ui`, then the same with --target
        File.join(CHECKOUT_BUILD, "release/libtaunus_ui.so"),
        File.join(CHECKOUT_BUILD, "x86_64-unknown-linux-gnu/release/libtaunus_ui.so"),
      ].compact

      P = Fiddle::TYPE_VOIDP
      U = Fiddle::TYPE_UINT64_T
      I = Fiddle::TYPE_INT
      L = Fiddle::TYPE_INT64_T
      FUNCS = {
        tui_version: [[], Fiddle::TYPE_UINT32_T],
        tui_set_dispatch: [[P], Fiddle::TYPE_VOID],
        tui_last_error: [[], P],
        tui_free: [[P], Fiddle::TYPE_VOID],
        tui_load: [[P, P, P, P], U],
        tui_describe: [[U], P],
        tui_get: [[U, P, P], P],
        tui_set: [[U, P, P, P], I],
        tui_on: [[U, P, P, U], I],
        tui_call: [[U, P, P, P], P],
        tui_show: [[U], I],
        tui_hide: [[U], I],
        tui_run: [[], I],
        tui_quit: [[], Fiddle::TYPE_VOID],
        tui_timer: [[U, I, U], U],
        tui_timer_stop: [[U], Fiddle::TYPE_VOID],
        tui_later: [[U], I],
        tui_language: [[], P],
        tui_is_tv: [[], I],
        tui_model_new: [[P], U],
        tui_model_free: [[U], Fiddle::TYPE_VOID],
        tui_model_len: [[U], L],
        tui_model_get: [[U, L], P],
        tui_model_edit: [[U, I, L, P], I],
      }.freeze

      def self.library
        @library ||= begin
          path = PLACES.find { |p| File.file?(p) } or
            raise Error, "libtaunus_ui.so not found (set TAUNUS_UI_LIB); " \
                         "looked in #{PLACES.join(', ')}"
          Fiddle.dlopen(path)
        end
      end

      FUNCS.each do |name, (args, ret)|
        define_singleton_method(name) do |*a|
          f = (@funcs ||= {})[name] ||= Fiddle::Function.new(library[name.to_s], args, ret)
          f.call(*a)
        end
      end

      # Program code the library calls: user id -> block, given the arguments (Array), returning
      # the result.
      @handlers = {}
      @lock = Mutex.new
      @next = 0

      def self.handler(&block)
        @lock.synchronize do
          @next += 1
          @handlers[@next] = block
          @next
        end
      end

      def self.forget(id) = @lock.synchronize { @handlers.delete(id) }

      def self.install
        return if @closure
        @closure = Fiddle::Closure::BlockCaller.new(Fiddle::TYPE_VOIDP, [U, P]) do |user, args|
          # never let an exception leave: it would unwind through Rust
          begin
            h = @lock.synchronize { @handlers[user] }
            out = h ? h.call(*UI.from_wire(JSON.parse(args.to_s))) : nil
            @result = JSON.generate(UI.to_wire(out))
          rescue Exception => e # rubocop:disable Lint/RescueException
            trace = e.backtrace&.first(5)&.join("\n  ")
            warn "taunus-ui: #{e.class}: #{e.message}\n  #{trace}"
            @result = "null"
          end
          # kept until the next call: the library reads it before then
          Fiddle::Pointer[@result]
        end
        tui_set_dispatch(Fiddle::Pointer.new(@closure.to_i))
      end

      # A string the library made: read and freed.
      def self.take(ptr)
        return nil if ptr.null?
        s = ptr.to_s.force_encoding(Encoding::UTF_8)
        tui_free(ptr)
        s
      end

      # nil / 0 from the library means the call failed: raise with its reason.
      def self.check(result)
        failed = result.is_a?(Fiddle::Pointer) ? result.null? : result.zero?
        return result unless failed
        raise Error, take(tui_last_error) || "taunus-ui call failed"
      end

      def self.json(ptr) = JSON.parse(take(check(ptr)))

      def self.str(s) = s.nil? ? nil : s.to_s
    end
  end
end
