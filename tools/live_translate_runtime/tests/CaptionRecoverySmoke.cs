using System.Net;
using System.Text;
using System.Text.Json;

static class CaptionRecoverySmoke
{
    static void Check(bool ok, string message) { if (!ok) throw new Exception(message); }

    internal static async Task Run()
    {
        using var stop = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var events = new List<string>();
        OfflineTranslation? worker = null;
        worker = new OfflineTranslation(
            (seq, en, vi) => { events.Add($"vi:{seq}:{en}:{vi}"); stop.Cancel(); },
            (seq, en) => { events.Add($"skip:{seq}:{en}"); worker!.Enqueue(2, "Next line."); },
            () => throw new Exception("unexpected session failure"), stop.Token);
        worker.Enqueue(1, "Long line.");
        int calls = 0;
        using var client = new HttpClient(new ReplyHandler(async (request, ct) =>
        {
            Check(request.RequestUri?.AbsolutePath == "/api/chat", "unexpected request path");
            using var body = JsonDocument.Parse(await request.Content!.ReadAsStringAsync(ct));
            Check(body.RootElement.GetProperty("model").GetString() == OfflineTranslation.Model, "model pin changed");
            Check(body.RootElement.GetProperty("options").GetProperty("num_predict").GetInt32() == 96, "output bound changed");
            return ++calls == 1 ? Reply("length", "partial must never be published") : Reply("stop", "Câu kế tiếp.");
        })) { BaseAddress = new Uri(OfflineTranslation.Endpoint) };
        try { await worker.RunQueue(client); }
        catch (OperationCanceledException) when (stop.IsCancellationRequested) { }
        Check(calls == 2 && events.SequenceEqual(new[] { "skip:1:Long line.", "vi:2:Next line.:Câu kế tiếp." }),
            "Only the truncated row may be skipped; the next exact row must still translate.");

        foreach (var invalid in new[] { Reply("length", "partial", "untrusted"), Reply("unknown", "bad"), Reply("length", null) })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(2));
            var invalidWorker = new OfflineTranslation((_, _, _) => throw new Exception("published invalid response"),
                (_, _) => throw new Exception("skipped an invalid response"), () => {}, timeout.Token);
            invalidWorker.Enqueue(1, "Sample.");
            using var fake = new HttpClient(new ReplyHandler((_, _) => Task.FromResult(invalid)))
                { BaseAddress = new Uri(OfflineTranslation.Endpoint) };
            try { await invalidWorker.RunQueue(fake); throw new Exception("invalid response must fail"); }
            catch (IOException) { }
        }

        using var cancelled = new CancellationTokenSource(TimeSpan.FromSeconds(2));
        var retired = new OfflineTranslation((_, _, _) => throw new Exception("published retired row"),
            (_, _) => throw new Exception("marked retired row"), () => {}, cancelled.Token);
        retired.Enqueue(1, "Sample.");
        using var race = new HttpClient(new ReplyHandler((_, _) =>
        {
            cancelled.Cancel();
            return Task.FromResult(Reply("length", "partial"));
        })) { BaseAddress = new Uri(OfflineTranslation.Endpoint) };
        try { await retired.RunQueue(race); throw new Exception("expected cancellation"); }
        catch (OperationCanceledException) when (cancelled.IsCancellationRequested) { }
        Console.WriteLine("PASS: authenticated output limit skips only one row, invalid envelopes fail, and cancellation suppresses stale output.");
    }

    static HttpResponseMessage Reply(string reason, string? text, string model = OfflineTranslation.Model)
        => new(HttpStatusCode.OK)
        {
            Content = new StringContent(JsonSerializer.Serialize(
                new { model, done = true, done_reason = reason, message = new { content = text } }), Encoding.UTF8, "application/json")
        };

    sealed class ReplyHandler(Func<HttpRequestMessage, CancellationToken, Task<HttpResponseMessage>> reply) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
            => reply(request, cancellationToken);
    }
}
