using System;
using System.Threading;
using Taunus.Clockd;

static class ClockdTest
{
    public static void Run()
    {
        // Exit code 0: every step saw the state it expected.
        using var clock = new ClockdClient();
        StateEvent? last = null;
        var changed = new AutoResetEvent(false);
        clock.StateReceived += s => { last = s; changed.Set(); };
        clock.Disconnected += e => Console.Error.WriteLine("disconnected: " + e?.Message);
        clock.Start();

        StateEvent Next(string what)
        {
            if (!changed.WaitOne(TimeSpan.FromSeconds(5)))
                throw new Exception("no state after: " + what);
            return last!;
        }

        Next("connect");

        bool[] weekdays = [true, true, true, true, true, false, false];
        clock.SaveAlarm(new Alarm
        {
            Hour = 6, Minute = 30, Label = "Wake up", On = true, Days = weekdays,
        });
        var s = Next("SaveAlarm");
        if (s.Clock.Alarms.Count != 1 || s.Clock.Alarms[0].Label != "Wake up"
            || s.Clock.Alarms[0].Id == 0 || !s.Clock.Alarms[0].Days[4])
            throw new Exception("alarm not kept");
        var id = s.Clock.Alarms[0].Id;

        clock.StartTimer(60_000);
        s = Next("StartTimer");
        if (s.Clock.Timer is not { EndMs: not null } t || t.TotalMs != 60_000)
            throw new Exception("timer not running");

        clock.PauseTimer();
        s = Next("PauseTimer");
        if (s.Clock.Timer is not { EndMs: null }) throw new Exception("timer not paused");

        clock.CancelTimer();
        if (Next("CancelTimer").Clock.Timer != null) throw new Exception("timer not cancelled");

        clock.StartStopwatch();
        if (Next("StartStopwatch").Clock.Stopwatch.SinceMs == null)
            throw new Exception("stopwatch not running");
        clock.ResetStopwatch();
        if (Next("ResetStopwatch").Clock.Stopwatch.SinceMs != null)
            throw new Exception("stopwatch not reset");

        clock.DeleteAlarm(id);
        if (Next("DeleteAlarm").Clock.Alarms.Count != 0) throw new Exception("alarm not deleted");
    }
}
