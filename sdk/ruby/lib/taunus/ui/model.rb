module Taunus
  module UI
    # A list the UI shows and keeps in step with: give it to a property (`ui.rows = model`) and
    # change it here; what the user edits in a row (a two-way bound field) lands back in it. Rows
    # are Hashes (structs) or plain values.
    class ListModel
      include Enumerable

      attr_reader :id

      def initialize(rows = [])
        @id = Native.check(Native.tui_model_new(JSON.generate(UI.to_wire(rows.to_a))))
        ObjectSpace.define_finalizer(self, ListModel.release(@id))
      end

      def self.release(id) = proc { Native.tui_model_free(id) }

      # The model behind a property's value, as read back from the UI.
      def self.from_wire(id)
        m = allocate
        m.instance_variable_set(:@id, id)
        m
      end

      def length
        n = Native.tui_model_len(@id)
        Native.check(0) if n.negative?
        n
      end
      alias size length

      def [](i)
        # checked here: -1 is the library's "every row" (to_a), not a row
        raise Error, "no row #{i}" if i.negative?

        UI.from_wire(Native.json(Native.tui_model_get(@id, i)))
      end

      def to_a = UI.from_wire(Native.json(Native.tui_model_get(@id, -1)))
      def each(&) = to_a.each(&)

      def []=(i, row)
        edit(0, i, row)
      end

      def insert(i, row) = tap { edit(1, i, row) }
      def push(row) = insert(length, row)
      alias << push

      def delete_at(i)
        row = self[i]
        edit(2, i, nil)
        row
      end

      # every row at once
      def replace(rows) = tap { edit(3, 0, rows.to_a) }
      def clear = replace([])

      def to_wire = { "$model" => @id }

      private

      def edit(op, i, row)
        Native.check(Native.tui_model_edit(@id, op, i, JSON.generate(UI.to_wire(row))))
      end
    end
  end
end
