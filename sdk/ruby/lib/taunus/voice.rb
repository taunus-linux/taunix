# frozen_string_literal: true

# Generated from session/voice/api.toml by tools/apigen. Do not edit; change the api.toml and regenerate.
require_relative "runtime"

module Taunus
module Voice
  # A speech recognition language (a Vosk model).
  class SpeechModel
    attr_accessor :code
    # In the language itself.
    attr_accessor :name
    attr_accessor :mb
    attr_accessor :installed
    # In use: every question goes to each language in use, the surest wins.
    attr_accessor :active
    # Downloading: how far; -1 when not.
    attr_accessor :percent
    attr_accessor :error

    def initialize(code: "", name: "", mb: 0, installed: false, active: false, percent: 0, error: "")
      @code = code
      @name = name
      @mb = mb
      @installed = installed
      @active = active
      @percent = percent
      @error = error
    end

    def self.from_h(h)
      new(
        code: h["code"].nil? ? "" : h["code"],
        name: h["name"].nil? ? "" : h["name"],
        mb: h["mb"].nil? ? 0 : h["mb"],
        installed: h["installed"].nil? ? false : h["installed"],
        active: h["active"].nil? ? false : h["active"],
        percent: h["percent"].nil? ? 0 : h["percent"],
        error: h["error"].nil? ? "" : h["error"]
      )
    end

    def to_h
      {
        "code" => @code,
        "name" => @name,
        "mb" => @mb,
        "installed" => @installed,
        "active" => @active,
        "percent" => @percent,
        "error" => @error
      }
    end
  end

  class SpeechState
    # How many languages may be in use at once.
    attr_accessor :max
    # Answers are read out (settings.json speak_answers).
    attr_accessor :speak
    attr_accessor :models

    def initialize(max: 0, speak: false, models: [])
      @max = max
      @speak = speak
      @models = models
    end

    def self.from_h(h)
      new(
        max: h["max"].nil? ? 0 : h["max"],
        speak: h["speak"].nil? ? false : h["speak"],
        models: h["models"].nil? ? [] : h["models"].map { |x| SpeechModel.from_h(x) }
      )
    end

    def to_h
      {
        "max" => @max,
        "speak" => @speak,
        "models" => @models.map { |x| x.to_h }
      }
    end
  end

  # What the assistant is doing.
  class VoiceEvent
    # listening, transcribing, thinking, answering, speaking (the answer is read out), done or idle.
    attr_accessor :voice

    def initialize(voice: "")
      @voice = voice
    end

    def self.from_h(h)
      new(
        voice: h["voice"].nil? ? "" : h["voice"]
      )
    end

    def to_h
      {
        "voice" => @voice
      }
    end
  end

  # The question as the assistant understood it.
  class HeardEvent
    attr_accessor :heard

    def initialize(heard: "")
      @heard = heard
    end

    def self.from_h(h)
      new(
        heard: h["heard"].nil? ? "" : h["heard"]
      )
    end

    def to_h
      {
        "heard" => @heard
      }
    end
  end

  # The answer so far, plain text.
  class AnswerEvent
    attr_accessor :answer

    def initialize(answer: "")
      @answer = answer
    end

    def self.from_h(h)
      new(
        answer: h["answer"].nil? ? "" : h["answer"]
      )
    end

    def to_h
      {
        "answer" => @answer
      }
    end
  end

  class ErrorEvent
    attr_accessor :error

    def initialize(error: "")
      @error = error
    end

    def self.from_h(h)
      new(
        error: h["error"].nil? ? "" : h["error"]
      )
    end

    def to_h
      {
        "error" => @error
      }
    end
  end

  # The speech recognition languages (to the client that asked, and to all when they change).
  class SpeechEvent
    attr_accessor :speech

    def initialize(speech: SpeechState.new)
      @speech = speech
    end

    def self.from_h(h)
      new(
        speech: h["speech"].nil? ? SpeechState.new : SpeechState.from_h(h["speech"])
      )
    end

    def to_h
      {
        "speech" => @speech.to_h
      }
    end
  end

  # The voice assistant: what it is doing, what it heard and its answer. Every client gets every event.
  class Client < Taunus::Client
    def initialize
      super("taunus-voice.sock")
    end

    # What the assistant is doing.
    def on_voice(&block)
      on(:voice, &block)
    end

    # The question as the assistant understood it.
    def on_heard(&block)
      on(:heard, &block)
    end

    # The answer so far, plain text.
    def on_answer(&block)
      on(:answer, &block)
    end

    def on_error(&block)
      on(:error, &block)
    end

    # The speech recognition languages (to the client that asked, and to all when they change).
    def on_speech(&block)
      on(:speech, &block)
    end

    private

    def handle(message)
      return emit(:voice, VoiceEvent.from_h(message)) if message.key?("voice")
      return emit(:heard, HeardEvent.from_h(message)) if message.key?("heard")
      return emit(:answer, AnswerEvent.from_h(message)) if message.key?("answer")
      return emit(:error, ErrorEvent.from_h(message)) if message.key?("error")
      return emit(:speech, SpeechEvent.from_h(message)) if message.key?("speech")
    end

    public

    # Chat: its language model is loading (the assistant keeps its own out of memory).
    def llm_loading
      send_json({ "llm" => "loading" })
    end

    # Chat: its language model is in memory; it stays until this connection closes.
    def llm_ready
      send_json({ "llm" => "ready" })
    end

    # Drop the question in progress (the shell: panel dismissed, or the device locked).
    def cancel
      send_json({ "cancel" => true })
    end

    # Stop reading the answer out (the answer stays; the state goes to done).
    def quiet
      send_json({ "quiet" => true })
    end

    # For tests: this audio (16 kHz, signed 16 bit, mono, raw) goes into the pipeline in place of the microphones.
    def feed(path)
      send_json({ "feed" => path })
    end

    # Send the speech recognition languages.
    def speech_list
      send_json({ "speech" => "list" })
    end

    def speech_download(code)
      send_json({ "speech_download" => code })
    end

    # Stop a download.
    def speech_cancel(code)
      send_json({ "speech_cancel" => code })
    end

    def speech_remove(code)
      send_json({ "speech_remove" => code })
    end

    # Use a language or stop using it (not past the maximum, not the last one).
    def speech_active(code, on)
      send_json({ "speech_active" => code, "on" => on })
    end

    # Read answers out or not; on: the voices of the languages in use are downloaded.
    def speak_answers(on)
      send_json({ "speak_answers" => on })
    end
  end
end
end
