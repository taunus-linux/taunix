// {title} ({app_id}): a Taunus service. Clients connect to $XDG_RUNTIME_DIR/{socket} and exchange
// one JSON object per line: requests in, answers and state out.
using System;
using System.Collections.Generic;
using System.IO;
using System.Net.Sockets;
using System.Text;
using System.Text.Json.Nodes;
using System.Threading;

static class Service
{
    const string SocketName = "{socket}";

    // One lock for the state and for writing, so lines never mix.
    static readonly object Lock = new();
    static long greeted;
    static readonly List<StreamWriter> Clients = new();

    static JsonObject State() => new() { ["state"] = new JsonObject { ["greeted"] = greeted } };

    static void Main()
    {
        var dir = Environment.GetEnvironmentVariable("XDG_RUNTIME_DIR") ?? "/tmp";
        var path = Path.Combine(dir, SocketName);
        File.Delete(path);
        var listener = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
        listener.Bind(new UnixDomainSocketEndPoint(path));
        // only programs of the same user may connect
        File.SetUnixFileMode(path, UnixFileMode.UserRead | UnixFileMode.UserWrite);
        listener.Listen(16);
        Console.Error.WriteLine($"{name}: listening on {path}");
        while (true)
        {
            var s = listener.Accept();
            new Thread(() => Client(s)) { IsBackground = true }.Start();
        }
    }

    static void Send(StreamWriter w, JsonNode v)
    {
        w.Write(v.ToJsonString() + "\n");
        w.Flush();
    }

    static void Client(Socket s)
    {
        using var stream = new NetworkStream(s, ownsSocket: true);
        var reader = new StreamReader(stream, Encoding.UTF8);
        var writer = new StreamWriter(stream, new UTF8Encoding(false));
        try
        {
            lock (Lock)
            {
                Send(writer, State());
                Clients.Add(writer);
            }
            string? line;
            while ((line = reader.ReadLine()) != null)
            {
                lock (Lock)
                {
                    JsonNode reply;
                    try { reply = Answer(JsonNode.Parse(line) as JsonObject ?? new JsonObject()); }
                    catch (System.Text.Json.JsonException e)
                    {
                        reply = new JsonObject { ["error"] = "not JSON: " + e.Message };
                    }
                    Send(writer, reply);
                }
            }
        }
        catch (IOException e) { Console.Error.WriteLine("{name}: a client: " + e.Message); }
        finally { lock (Lock) Clients.Remove(writer); }
    }

    // One request; changes to the state go to every client.
    static JsonNode Answer(JsonObject req)
    {
        if (req["hello"] is JsonValue v && v.TryGetValue(out string? who))
        {
            greeted++;
            var st = State();
            // clients that went away are dropped
            Clients.RemoveAll(c =>
            {
                try { Send(c, st.DeepClone()); return false; }
                catch (IOException) { return true; }
            });
            return new JsonObject { ["greeting"] = $"Hello, {who}!" };
        }
        return new JsonObject { ["error"] = "unknown request" };
    }
}
