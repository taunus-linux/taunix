// The parity app in C#, on the generated sdk/csharp bindings. Same sequence and output as spec.md.
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Globalization;
using System.Text;
using Taunus.Clockd;

var I = CultureInfo.InvariantCulture;
string[] letters = { "M", "T", "W", "T", "F", "S", "S" };

static string Num(long? x) =>
    x.HasValue ? x.Value.ToString(CultureInfo.InvariantCulture) : "null";

string Render(string label, StateEvent state)
{
    var c = state.Clock;
    var s = new StringBuilder();
    s.Append($"== {label} ==\nalarms:\n");
    var alarms = new List<Alarm>(c.Alarms);
    alarms.Sort((a, b) => a.Id.CompareTo(b.Id));
    if (alarms.Count == 0) s.Append("  (none)\n");
    foreach (var a in alarms)
    {
        var days = new StringBuilder();
        for (int i = 0; i < 7; i++) days.Append(a.Days[i] ? letters[i] : ".");
        var time = $"{a.Hour.ToString("D2", I)}:{a.Minute.ToString("D2", I)}";
        var on = a.On ? "true" : "false";
        s.Append($"  id={a.Id.ToString(I)} {time} on={on} days={days} label={a.Label}\n");
    }
    var t = c.Timer;
    s.Append(t is null
        ? "timer: none\n"
        : $"timer: total={Num(t.TotalMs)} end={Num(t.EndMs)} left={Num(t.LeftMs)}\n");
    var w = c.Stopwatch;
    s.Append(w is null
        ? "stopwatch: none\n"
        : $"stopwatch: since={Num(w.SinceMs)} acc={Num(w.AccMs)} "
            + $"laps={w.Laps.Count.ToString(I)}\n");
    var r = c.Ringing;
    s.Append(r is null ? "ringing: none\n" : $"ringing: {r.Kind} {r.Label}\n");
    s.Append($"now={Num(state.Now)}");
    return s.ToString();
}

var states = new BlockingCollection<StateEvent>(new ConcurrentQueue<StateEvent>());
using var clock = new ClockdClient();
clock.StateReceived += s => states.Add(s);
clock.Start();

StateEvent Next() => states.Take();

var blocks = new List<string>();
var state = Next();
blocks.Add(Render("connect", state));

var weekdays = new[] { true, true, true, true, true, false, false };
clock.SaveAlarm(new Alarm { Hour = 6, Minute = 30, Days = weekdays, Label = "Wake up", On = true });
blocks.Add(Render("add wake", Next()));

var weekend = new[] { false, false, false, false, false, true, true };
clock.SaveAlarm(new Alarm { Hour = 7, Minute = 0, Days = weekend, Label = "Weekend", On = true });
state = Next();
blocks.Add(Render("add weekend", state));

clock.StartTimer(60000);
blocks.Add(Render("timer", Next()));

clock.StartStopwatch();
blocks.Add(Render("stopwatch", Next()));

clock.PauseTimer();
blocks.Add(Render("pause timer", Next()));

ulong first = ulong.MaxValue;
foreach (var a in state.Clock.Alarms) if (a.Id < first) first = a.Id;
clock.DeleteAlarm(first);
blocks.Add(Render("delete wake", Next()));

Console.WriteLine(string.Join("\n\n", blocks));
