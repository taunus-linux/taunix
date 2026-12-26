using System;
using System.Collections.Concurrent;
using System.IO;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using Taunus.Auth;
using Taunus.Shell;
using Taunus.Voice;

// The services that are not run here (voice, the shell, the passcode proof): each against a
// stand-in server that speaks the same protocol, so the generated clients are checked against the
// wire format.
static class ServicesTest
{
    static void Check(bool ok, string what)
    {
        if (!ok) throw new Exception("failed: " + what);
    }

    static Socket Listen(string dir, string name)
    {
        var server = new Socket(AddressFamily.Unix, SocketType.Stream, ProtocolType.Unspecified);
        server.Bind(new UnixDomainSocketEndPoint(Path.Combine(dir, name)));
        server.Listen(8);
        return server;
    }

    /// One line of text per connection; the answer goes back.
    static BlockingCollection<string> ServeText(Socket server, string answer)
    {
        var lines = new BlockingCollection<string>();
        new Thread(() =>
        {
            while (true)
            {
                using var c = server.Accept();
                using var stream = new NetworkStream(c, ownsSocket: false);
                using var r = new StreamReader(stream, new UTF8Encoding(false));
                lines.Add(r.ReadToEnd().Trim());
                if (answer.Length > 0) c.Send(Encoding.UTF8.GetBytes(answer));
            }
        }) { IsBackground = true }.Start();
        return lines;
    }

    static string Take(BlockingCollection<string> q)
    {
        if (!q.TryTake(out var s, TimeSpan.FromSeconds(5)))
            throw new Exception("failed: nothing arrived");
        return s;
    }

    public static void Run()
    {
        var dir = Path.Combine(Path.GetTempPath(), "tsv" + Environment.ProcessId);
        Directory.CreateDirectory(dir);
        Environment.SetEnvironmentVariable("XDG_RUNTIME_DIR", dir);
        try
        {
            // voice: the server sends events as JSON lines and reads requests
            var voiceServer = Listen(dir, "taunus-voice.sock");
            var fromClient = new BlockingCollection<string>();
            new Thread(() =>
            {
                using var s = voiceServer.Accept();
                s.Send(Encoding.UTF8.GetBytes(
                    "{\"voice\":\"listening\"}\n{\"heard\":\"what time is it\"}\n"
                    + "{\"answer\":\"Half past six.\"}\n{\"error\":\"offline\"}\n"));
                using var stream = new NetworkStream(s, ownsSocket: false);
                using var r = new StreamReader(stream, new UTF8Encoding(false));
                while (r.ReadLine() is { } line) fromClient.Add(line);
            }) { IsBackground = true }.Start();

            using var voice = new VoiceClient();
            var seen = new BlockingCollection<string>();
            voice.VoiceReceived += e => seen.Add("voice " + e.Voice);
            voice.HeardReceived += e => seen.Add("heard " + e.Heard);
            voice.AnswerReceived += e => seen.Add("answer " + e.Answer);
            voice.ErrorReceived += e => seen.Add("error " + e.Error);
            voice.Start();
            var events = new[] { Take(seen), Take(seen), Take(seen), Take(seen) };
            var got = string.Join("|", events);
            const string Expected =
                "voice listening|heard what time is it|answer Half past six.|error offline";
            Check(got == Expected, "voice events: " + got);
            voice.LlmReady();
            voice.Cancel();
            voice.Feed("/tmp/a.raw");
            var lines = new[] { Take(fromClient), Take(fromClient), Take(fromClient) };
            var requests = string.Join("|", lines);
            const string Requests =
                "{\"llm\":\"ready\"}|{\"cancel\":true}|{\"feed\":\"/tmp/a.raw\"}";
            Check(requests == Requests, "voice requests: " + requests);

            // the shell
            var shellLines = ServeText(Listen(dir, "taunus-shell.sock"), "pong");
            var shell = new ShellClient();
            Check(shell.Ping() == "pong", "Ping answers");
            shell.OpenApp("org.taunus.Hello");
            shell.OpenSettings("wifi");
            shell.GoHome();
            shell.ShowRecents();
            shell.GoBack();
            var sent = new string[6];
            for (var i = 0; i < sent.Length; i++) sent[i] = Take(shellLines);
            var shellSent = string.Join("|", sent);
            Check(shellSent == "ping|open org.taunus.Hello|settings wifi|home|recents|back",
                "shell lines: " + shellSent);
            try
            {
                shell.OpenApp("a\nlock");
                throw new Exception("failed: a line break got through");
            }
            catch (ArgumentException) { }

            // the passcode proof
            var authServer = Listen(dir, "taunus-auth.sock");
            var authLines = ServeText(authServer, "taunus-auth-v1.1000.test.00.1.2.ff");
            var token = new AuthClient().RequestProof("test", new string('a', 32));
            Check(token.StartsWith("taunus-auth-v1.", StringComparison.Ordinal), "auth token");
            Check(Take(authLines) == "test " + new string('a', 32), "auth line");
        }
        finally
        {
            Directory.Delete(dir, true);
        }
    }
}
