using System.Net.Http;
using System.Text.RegularExpressions;

static class GemmaCaptionSmoke
{
    // Explicit sterile test entry point. It exercises the product prompt and queue
    // against already-provisioned loopback Gemma, not the Windows ownership check.
    internal static async Task Run()
    {
        using var transport = new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false };
        using var client = new HttpClient(transport) { BaseAddress = new Uri(OfflineTranslation.Endpoint) };

        var warmup = await TwoRows(client, "The pipeline runs in Azure DevOps.", "Asher will review the ticket.", lookahead: false);
        Require(warmup[0]?.Contains("Azure DevOps", StringComparison.OrdinalIgnoreCase) == true &&
            warmup[1]?.Contains("Asher", StringComparison.OrdinalIgnoreCase) == true, "Names must survive.");

        var postponement = await TwoRows(client, "Let's postpone until", "Next Thursday at three", lookahead: true);
        Require(postponement[0]?.Contains("hoãn", StringComparison.OrdinalIgnoreCase) == true &&
            !Regex.IsMatch(postponement[0]!, @"thứ năm|ba giờ|\b3\b|[{}]", RegexOptions.IgnoreCase) &&
            Regex.IsMatch(postponement[1] ?? "", @"thứ năm", RegexOptions.IgnoreCase) &&
            Regex.IsMatch(postponement[1] ?? "", @"ba giờ|\b3\b", RegexOptions.IgnoreCase),
            "Do not copy Thursday/time into the first caption.");
        var deploy = await TwoRows(client, "Do not deploy until", "The results come back", lookahead: true);
        Require(Regex.IsMatch(deploy[0] ?? "", "đừng|không", RegexOptions.IgnoreCase) &&
            !Regex.IsMatch(deploy[0] ?? "", "kết quả|[{}]", RegexOptions.IgnoreCase) &&
            Regex.IsMatch(deploy[1] ?? "", "kết quả", RegexOptions.IgnoreCase),
            "Preserve negation, not the results reference.");

        const string longLine = "For the security and finance teams, remember that this instruction applies to every region, including Europe and Southeast Asia. Please do not restart production until Sarah confirms that all database backups are complete, the deployment checklist has been signed, and the team has notified everyone who is using the billing dashboard. If any of these checks fail, keep the service running, message Asher, and schedule a fresh review for Thursday at three in the afternoon.";
        var afterCutoff = await TwoRows(client, longLine, "The pipeline runs in Azure DevOps.", lookahead: false);
        Require(afterCutoff[0] is null && afterCutoff[1]?.Contains("Azure DevOps", StringComparison.OrdinalIgnoreCase) == true,
            "A real truncated reply must not publish partial output or stop the next row.");
        Console.WriteLine("PASS: real local Gemma kept names, negation and both clause boundaries, skipped a truncated row and translated the following row.");
    }

    static void Require(bool condition, string message) { if (!condition) throw new Exception(message); }

    static async Task<string?[]> TwoRows(HttpClient client, string first, string second, bool lookahead)
    {
        using var done = new CancellationTokenSource(TimeSpan.FromSeconds(45));
        var rows = new List<string?>();
        OfflineTranslation? worker = null;
        void Collect(long seq, string en, string? vi)
        {
            Require(seq == rows.Count + 1 && en == (seq == 1 ? first : second), "Unexpected caption identity.");
            rows.Add(vi);
            if (seq == 2) done.Cancel();
            else if (!lookahead) worker!.Enqueue(2, second);
        }
        worker = new OfflineTranslation(Collect, (seq, en, _) => Collect(seq, en, null), () => {}, done.Token);
        worker.Enqueue(1, first);
        var task = worker.RunQueue(client);
        if (lookahead) worker.Enqueue(2, second);
        try { await task; }
        catch (OperationCanceledException) when (done.IsCancellationRequested) { }
        Require(rows.Count == 2, "Expected two terminal row events.");
        return rows.ToArray();
    }
}
