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
            (seq, en, reason) => { events.Add($"skip:{seq}:{en}:{reason}"); worker!.Enqueue(2, "Next line."); },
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
        Check(calls == 2 && events.SequenceEqual(new[] { "skip:1:Long line.:length", "vi:2:Next line.:Câu kế tiếp." }),
            "Only the truncated row may be skipped; the next exact row must still translate.");

        using var emptyStop = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var emptyEvents = new List<string>();
        OfflineTranslation? emptyWorker = null;
        emptyWorker = new OfflineTranslation(
            (seq, en, vi) => { emptyEvents.Add($"vi:{seq}:{en}:{vi}"); emptyStop.Cancel(); },
            (seq, en, reason) => { emptyEvents.Add($"skip:{seq}:{en}:{reason}"); if (seq < 4) emptyWorker!.Enqueue(seq + 1, $"Line {seq + 1}."); },
            () => throw new Exception("unexpected empty-result failure"), emptyStop.Token);
        emptyWorker.Enqueue(1, "Line 1.");
        int emptyCalls = 0;
        var emptyReplies = new[] { "", "   ", " <caption> </caption> ", "Câu kế tiếp." };
        using (var emptyClient = new HttpClient(new ReplyHandler((_, _) => Task.FromResult(
            Reply("stop", emptyReplies[Math.Min(emptyCalls++, emptyReplies.Length - 1)]))))
            { BaseAddress = new Uri(OfflineTranslation.Endpoint) })
        {
            try { await emptyWorker.RunQueue(emptyClient); }
            catch (OperationCanceledException) when (emptyStop.IsCancellationRequested) { }
        }
        Check(emptyEvents.SequenceEqual(new[] { "skip:1:Line 1.:empty", "skip:2:Line 2.:empty", "skip:3:Line 3.:empty", "vi:4:Line 4.:Câu kế tiếp." }),
            "Empty successful output must terminate exactly one row and recover the next row.");

        using var evictionStop = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var evictionStarted = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var evictionRelease = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var evictionEvents = new List<string>();
        OfflineTranslation? evictionWorker = null;
        evictionWorker = new OfflineTranslation(
            (seq, en, vi) => { evictionEvents.Add($"vi:{seq}:{en}:{vi}"); if (seq == 3) evictionStop.Cancel(); },
            (seq, en, reason) => evictionEvents.Add($"skip:{seq}:{en}:{reason}"),
            () => throw new Exception("unexpected eviction failure"), evictionStop.Token);
        evictionWorker.Enqueue(1, "First line.");
        using (var evictionClient = new HttpClient(new ReplyHandler(async (_, ct) =>
        {
            if (!evictionStarted.Task.IsCompleted) { evictionStarted.SetResult(); await evictionRelease.Task.WaitAsync(ct); return Reply("stop", "Dòng đầu."); }
            return Reply("stop", "Dòng ba.");
        })) { BaseAddress = new Uri(OfflineTranslation.Endpoint) })
        {
            var evictionRun = evictionWorker.RunQueue(evictionClient);
            await evictionStarted.Task.WaitAsync(evictionStop.Token);
            evictionWorker.Enqueue(2, "Second line.");
            evictionWorker.Enqueue(3, "Third line.");
            evictionRelease.SetResult();
            try { await evictionRun; }
            catch (OperationCanceledException) when (evictionStop.IsCancellationRequested) { }
        }
        Check(evictionEvents.SequenceEqual(new[] { "skip:2:Second line.:evicted", "vi:1:First line.:Dòng đầu.", "vi:3:Third line.:Dòng ba." }),
            "Evicting a waiting row must not block an older in-flight translation.");

        foreach (var failure in new Func<Exception>[] {
            () => new HttpRequestException("simulated transport failure"),
            () => new TaskCanceledException("simulated request deadline") })
        {
            using var failureStop = new CancellationTokenSource(TimeSpan.FromSeconds(5));
            var failureEvents = new List<string>();
            OfflineTranslation? failureWorker = null;
            int unavailable = 0, failureCalls = 0;
            failureWorker = new OfflineTranslation(
                (seq, en, vi) => { failureEvents.Add($"vi:{seq}:{en}:{vi}"); failureWorker!.Enqueue(2, "After failure."); },
                (_, _, _) => throw new Exception("failure must not skip"),
                () => unavailable++, failureStop.Token);
            failureWorker.Enqueue(1, "Before failure.");
            using var failureClient = new HttpClient(new ReplyHandler((_, _) =>
                Task.FromResult(++failureCalls == 1 ? Reply("stop", "Trước lỗi.") : throw failure())))
                { BaseAddress = new Uri(OfflineTranslation.Endpoint) };
            await failureWorker.RunGuarded(() => failureWorker.RunQueue(failureClient));
            Check(failureEvents.SequenceEqual(new[] { "vi:1:Before failure.:Trước lỗi." }) && unavailable == 1 && failureCalls == 2,
                "A managed upstream failure must report unavailable after preserving prior VI.");
        }

        using var retiredToken = new CancellationTokenSource();
        retiredToken.Cancel();
        int retiredUnavailable = 0;
        var retiredWorker = new OfflineTranslation((_, _, _) => {}, (_, _, _) => {}, () => retiredUnavailable++, retiredToken.Token);
        await retiredWorker.RunGuarded(async () => { await Task.Yield(); throw new OperationCanceledException(retiredToken.Token); });
        Check(retiredUnavailable == 0, "A cancelled session must suppress unavailable output.");

        foreach (var invalid in new[] { Reply("length", "partial", "untrusted"), Reply("unknown", "bad"), Reply("length", null) })
        {
            using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(2));
            var invalidWorker = new OfflineTranslation((_, _, _) => throw new Exception("published invalid response"),
            (_, _, _) => throw new Exception("skipped an invalid response"), () => {}, timeout.Token);
            invalidWorker.Enqueue(1, "Sample.");
            using var fake = new HttpClient(new ReplyHandler((_, _) => Task.FromResult(invalid)))
                { BaseAddress = new Uri(OfflineTranslation.Endpoint) };
            try { await invalidWorker.RunQueue(fake); throw new Exception("invalid response must fail"); }
            catch (IOException) { }
        }

        using var cancelled = new CancellationTokenSource(TimeSpan.FromSeconds(2));
        var retired = new OfflineTranslation((_, _, _) => throw new Exception("published retired row"),
            (_, _, _) => throw new Exception("marked retired row"), () => {}, cancelled.Token);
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
