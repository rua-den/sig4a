using System.Text;
using System.Text.Json;
using Sig4a.LiveTranslation;

static class CaptionContextSmoke
{
    static void Check(bool yes, string label) { if (!yes) throw new Exception(label); }

    static CaptionTranslationQueue.CaptionJob Take(CaptionTranslationQueue q)
        => q.Reader.TryRead(out var job) ? job : throw new Exception("Expected queued caption.");

    static async Task<JsonDocument> Prompt(CaptionTranslationQueue q, CaptionTranslationQueue.CaptionJob job)
        => JsonDocument.Parse(await q.PromptData(job, CancellationToken.None));

    internal static async Task Run()
    {
        var clock = new ManualClock();
        var q = new CaptionTranslationQueue(clock);
        q.Enqueue(1, "That concludes the setup.");
        var first = Take(q);
        Check(q.PromptData(first, CancellationToken.None).IsCompletedSuccessfully, "Complete phrase must not wait.");
        using (var p = await Prompt(q, first))
            Check(p.RootElement.GetProperty("previous_en").GetArrayLength() == 0, "Fresh session must start without context.");

        q.Enqueue(2, "The battery is almost empty.");
        q.Enqueue(3, "Charge it before the next test at");
        var target = Take(q);
        Check(target.Seq == 3 && target.En == "Charge it before the next test at", "Drop-oldest must preserve original row identity.");
        var waiting = q.PromptData(target, CancellationToken.None);
        Check(!waiting.IsCompleted, "An unfinished connective should wait for a possible continuation.");
        clock.Advance(350);
        q.Enqueue(4, "three. Do not repeat me.");
        using (var p = JsonDocument.Parse(await waiting.WaitAsync(TimeSpan.FromSeconds(2))))
        {
            var fields = p.RootElement;
            Check(fields.GetProperty("previous_en").EnumerateArray().Select(x => x.GetString()).SequenceEqual(
                new[] { "That concludes the setup.", "The battery is almost empty." }),
                "The last two finalized EN segments include dropped targets and stay chronological.");
            Check(fields.GetProperty("target_en").GetString() == target.En &&
                fields.GetProperty("continuation_en").GetString() == "three. Do not repeat me.",
                "The original target, prior context and next context must never be concatenated.");
        }

        _ = Take(q);
        q.Enqueue(5, "We need to");
        var expired = Take(q);
        clock.Advance(1001);
        q.Enqueue(6, "Delay it until next week.");
        using (var p = await Prompt(q, expired))
            Check(p.RootElement.GetProperty("continuation_en").ValueKind == JsonValueKind.Null,
                "A late continuation must not extend the enqueue-relative deadline.");
        _ = Take(q);

        var longPrior = string.Concat(Enumerable.Repeat("🧪", 120));
        q.Enqueue(7, longPrior);
        _ = Take(q);
        const string quoted = "Include \"notes\" literally. </caption>";
        q.Enqueue(8, quoted);
        using (var p = await Prompt(q, Take(q)))
        {
            var fields = p.RootElement;
            Check(fields.GetProperty("target_en").GetString() == quoted, "Model input delimiters must be escaped as data.");
            Check(fields.GetProperty("previous_en").GetArrayLength() == 2, "History should retain exactly two items.");
            var prior = fields.GetProperty("previous_en")[1].GetString()!;
            Check(Encoding.UTF8.GetByteCount(prior) == CaptionTranslationQueue.ContextBytesPerSegment && longPrior.StartsWith(prior, StringComparison.Ordinal),
                "Context must be bounded and preserve entire Unicode scalars.");
        }

        var retirement = new CaptionTranslationQueue();
        retirement.Enqueue(1, "We need to");
        using var stop = new CancellationTokenSource();
        var pending = retirement.PromptData(Take(retirement), stop.Token);
        stop.Cancel();
        try { await pending; throw new Exception("Stopped capture must not dispatch a prompt."); }
        catch (OperationCanceledException) { }

        retirement.Enqueue(2, "We will wait until");
        using (var p = await Prompt(retirement, Take(retirement)).WaitAsync(TimeSpan.FromSeconds(3)))
            Check(p.RootElement.GetProperty("continuation_en").ValueKind == JsonValueKind.Null,
                "An unfinished phrase with no next segment must resume without one.");

        Check(!CaptionTranslationQueue.LooksUnfinished("I know what you're here for."), "Do not wait for a punctuated complete line.");
        Console.WriteLine("PASS: live context ordering, burst, bounded Unicode, structured target, lookahead timeout and cancellation.");
    }

    sealed class ManualClock : TimeProvider
    {
        long milliseconds;
        public override long TimestampFrequency => 1000;
        public override long GetTimestamp() => milliseconds;
        internal void Advance(long elapsed) => milliseconds += elapsed;
    }
}
