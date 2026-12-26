using System;
using System.Threading;
using System.Threading.Tasks;
using Taunus;
using Taunus.Accountsd;

// Against a running taunus-accountsd (no accounts needed): state, replies with a rid, an error
// reply.
static class AccountsdTest
{
    static void Check(bool ok, string what)
    {
        if (!ok) throw new Exception("failed: " + what);
    }

    public static void Run()
    {
        using var acc = new AccountsdClient();
        StateEvent? first = null;
        var got = new ManualResetEventSlim();
        acc.StateReceived += s => { first = s; got.Set(); };
        acc.Start();
        Check(got.Wait(TimeSpan.FromSeconds(5)), "state on connecting");

        var state = acc.GetState().GetAwaiter().GetResult();
        Check(state.Accounts.Count == first!.Accounts.Count, "GetState answers with the state");

        var range = new TimeRange { From = 0, To = 4_000_000_000_000 };
        var list = acc.ListEvents(range).GetAwaiter().GetResult();
        Check(list.Events.Count == 0, "ListEvents answers with a list");

        try
        {
            var account = new NewAccount { Kind = "nonsense", Name = "x" };
            acc.AddAccount(account).GetAwaiter().GetResult();
            throw new Exception("failed: a nonsense account was added");
        }
        catch (ApiException e)
        {
            Check(e.Message.Length > 0, "the error says why");
        }

        acc.CancelLogin();
        acc.ForgetConversation();
        acc.Sync();
        Check(acc.GetState().GetAwaiter().GetResult().Accounts.Count == 0, "still no accounts");
    }
}
