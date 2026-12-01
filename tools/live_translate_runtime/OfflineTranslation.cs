using System.Buffers.Binary;
using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Security.Cryptography.X509Certificates;
using System.Text.Json;
using Sig4a.LiveTranslation;

// Fixed local Ollama backend. Renderer input can never change endpoint/model.
sealed class OfflineTranslation(Action<long, string, string> translated, Action<long, string, string> skipped, Action unavailable, CancellationToken sessionToken)
{
    internal const string Endpoint = "http://127.0.0.1:11434";
    internal const string Model = "gemma4:e2b:local";
    const int TcpStateEstablished = 5, TcpOwnerPidAll = 5, AddressFamilyInet = 2, EntrySize = 24;
    readonly CaptionTranslationQueue queue = new(itemDropped: (seq, en) => skipped(seq, en, "evicted"));
    internal bool Released { get; private set; } = true;
    internal event Action? InferenceDispatched;
    internal void Enqueue(long seq, string en) => queue.Enqueue(seq, en);

    internal Task Run() => RunGuarded(RunCore);

    async Task RunCore()
    {
        int? pinnedPid = null;
        DateTime? pinnedStart = null;
        using var transport = new SocketsHttpHandler { UseProxy = false, AllowAutoRedirect = false, PooledConnectionLifetime = TimeSpan.Zero, ConnectTimeout = TimeSpan.FromSeconds(1), ConnectCallback = (ctx, ct) =>
        {
            if (ctx.DnsEndPoint.Host != "127.0.0.1" || ctx.DnsEndPoint.Port != 11434) throw new IOException();
            return OwnedOllamaSocket(11434, ct, (pid, start) => {
                if (pinnedPid is null) { pinnedPid = pid; pinnedStart = start; return true; }
                return pinnedPid == pid && pinnedStart == start;
            });
        }};
        using var client = new HttpClient(transport) { BaseAddress = new Uri(Endpoint), Timeout = Timeout.InfiniteTimeSpan };
        using (var preflight = CancellationTokenSource.CreateLinkedTokenSource(sessionToken))
        {
            preflight.CancelAfter(TimeSpan.FromSeconds(3));
            using var version = await client.GetAsync("/api/version", HttpCompletionOption.ResponseHeadersRead, preflight.Token);
            version.EnsureSuccessStatusCode();
            if (version.Content.Headers.ContentLength is > 16_384) throw new IOException();
            using var versionDoc = JsonDocument.Parse(await ReadBounded(version.Content, 16_384, preflight.Token));
            if (!Version.TryParse(versionDoc.RootElement.GetProperty("version").GetString(), out var daemonVersion) || daemonVersion < new Version(0, 40, 13)) throw new IOException("Ollama version lacks local model routing");
            using var response = await client.GetAsync("/api/tags", HttpCompletionOption.ResponseHeadersRead, preflight.Token);
            response.EnsureSuccessStatusCode();
            if (response.Content.Headers.ContentLength is > 262_144) throw new IOException();
            using var doc = JsonDocument.Parse(await ReadBounded(response.Content, 262_144, preflight.Token), new JsonDocumentOptions { MaxDepth = 8 });
            if (!HasExactLocalModel(doc.RootElement)) throw new IOException("gemma4:e2b is not installed locally");
        }
        await RunQueue(client).ConfigureAwait(false);
    }

    internal async Task RunGuarded(Func<Task> work)
    {
        try { await work().ConfigureAwait(false); }
        catch (OperationCanceledException) when (sessionToken.IsCancellationRequested) { }
        catch (Exception) { unavailable(); }
    }

    internal async Task RunQueue(HttpClient client)
    {
        await foreach (var job in queue.Reader.ReadAllAsync(sessionToken))
        {
            var promptData = await queue.PromptData(job, sessionToken).ConfigureAwait(false);
            using var deadline = CancellationTokenSource.CreateLinkedTokenSource(sessionToken);
            deadline.CancelAfter(TimeSpan.FromSeconds(20));
            using var request = new HttpRequestMessage(HttpMethod.Post, "/api/chat")
            {
                Content = new ByteArrayContent(JsonSerializer.SerializeToUtf8Bytes(new { model = Model, stream = false, think = false, options = new { temperature = 0, num_predict = 96 }, messages = new object[] { new { role = "system", content = CaptionTranslationQueue.SystemPrompt }, new { role = "user", content = promptData } } }))
            };
            request.Content.Headers.ContentType = new("application/json");
            InferenceDispatched?.Invoke();
            using var response = await client.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, deadline.Token);
            response.EnsureSuccessStatusCode();
            if (response.Content.Headers.ContentLength is > 262_144) throw new IOException();
            using var doc = JsonDocument.Parse(await ReadBounded(response.Content, 262_144, deadline.Token), new JsonDocumentOptions { MaxDepth = 12 });
            var root = doc.RootElement;
            if (root.GetProperty("model").GetString() != Model || !root.GetProperty("done").GetBoolean())
                throw new IOException("unverified local response");
            var reason = root.GetProperty("done_reason").GetString();
            var vi = root.GetProperty("message").GetProperty("content").GetString()
                ?? throw new IOException("missing local response content");
            sessionToken.ThrowIfCancellationRequested();
            if (reason == "length")
            {
                // A verified cut-off is a failure of this caption, not of the daemon.
                skipped(job.Seq, job.En, "length");
                continue;
            }
            if (reason != "stop") throw new IOException("unverified local response");
            var output = StripCaptionTags(vi);
            if (output.Length > 0)
                translated(job.Seq, job.En, output);
            else
                skipped(job.Seq, job.En, "empty");
        }
    }

    static bool HasExactLocalModel(JsonElement root)
    {
        if (!root.TryGetProperty("models", out var models) || models.ValueKind != JsonValueKind.Array) return false;
        foreach (var model in models.EnumerateArray())
        {
            var name = model.TryGetProperty("name", out var n) ? n.GetString() : null;
            var id = model.TryGetProperty("model", out var m) ? m.GetString() : null;
            if ((name == "gemma4:e2b" || name == Model) && (id == "gemma4:e2b" || id == Model) && !model.TryGetProperty("remote_host", out _) && !model.TryGetProperty("remote_model", out _)) return true;
        }
        return false;
    }

    static string StripCaptionTags(string text)
    {
        text = text.Trim();
        if (text.StartsWith("<caption>", StringComparison.OrdinalIgnoreCase) && text.EndsWith("</caption>", StringComparison.OrdinalIgnoreCase))
            text = text[9..^10].Trim();
        return text;
    }

    static async Task<byte[]> ReadBounded(HttpContent content, int max, CancellationToken ct)
    {
        await using var stream = await content.ReadAsStreamAsync(ct);
        using var output = new MemoryStream();
        var buffer = new byte[8192];
        while (true)
        {
            int read = await stream.ReadAsync(buffer.AsMemory(), ct);
            if (read == 0) return output.ToArray();
            if (output.Length + read > max) throw new IOException("response too large");
            output.Write(buffer, 0, read);
        }
    }

    static async ValueTask<Stream> OwnedOllamaSocket(int port, CancellationToken ct, Func<int, DateTime, bool>? pin = null)
    {
        var socket = new Socket(AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp);
        try
        {
            await socket.ConnectAsync(new IPEndPoint(IPAddress.Loopback, port), ct);
            var localPort = ((IPEndPoint)socket.LocalEndPoint!).Port;
            int pid = FindConnectedOwner(port, localPort);
            if (pid <= 0) throw new IOException();
            using var process = Process.GetProcessById(pid);
            if (process.HasExited || !string.Equals(process.ProcessName, "ollama", StringComparison.OrdinalIgnoreCase)) throw new IOException();
            string? path = null;
            try { path = process.MainModule?.FileName; } catch { }
            if (path is null || !string.Equals(Path.GetFileName(path), "ollama.exe", StringComparison.OrdinalIgnoreCase) || !TrustedOllama(path)) throw new IOException();
            if (pin is not null && !pin(pid, process.StartTime.ToUniversalTime())) throw new IOException("Ollama listener changed");
            return new NetworkStream(socket, ownsSocket: true);
        }
        catch { socket.Dispose(); throw; }
    }

    static bool TrustedOllama(string path)
    {
        try
        {
            if (!VerifyWinTrust(path)) return false;
            using var certificate = new X509Certificate2(X509Certificate.CreateFromSignedFile(path));
            return certificate.GetNameInfo(X509NameType.SimpleName, false) == "Ollama Inc.";
        }
        catch { return false; }
    }

    [StructLayout(LayoutKind.Sequential)]
    struct WinTrustFileInfo { internal uint cbStruct; internal IntPtr filePath; internal IntPtr file; internal IntPtr file2; }
    [StructLayout(LayoutKind.Sequential)]
    struct WinTrustData
    {
        internal uint cbStruct; internal IntPtr policy; internal IntPtr sip; internal uint uiChoice;
        internal uint revocation; internal uint unionChoice; internal IntPtr file; internal uint stateAction;
        internal IntPtr state; internal IntPtr url; internal uint providerFlags; internal uint uiContext; internal IntPtr signatureSettings;
    }
    [DllImport("wintrust.dll", ExactSpelling = true, SetLastError = true)]
    static extern int WinVerifyTrust(IntPtr hwnd, ref Guid action, IntPtr data);
    const uint WtdUiNone = 2, WtdChoiceFile = 1, WtdStateVerify = 1, WtdStateClose = 2, WtdCacheOnly = 0x1000;
    static bool VerifyWinTrust(string path)
    {
        IntPtr wide = Marshal.StringToCoTaskMemUni(path), file = Marshal.AllocHGlobal(Marshal.SizeOf<WinTrustFileInfo>()), data = Marshal.AllocHGlobal(Marshal.SizeOf<WinTrustData>());
        try
        {
            Marshal.StructureToPtr(new WinTrustFileInfo { cbStruct = (uint)Marshal.SizeOf<WinTrustFileInfo>(), filePath = wide }, file, false);
            var trust = new WinTrustData { cbStruct = (uint)Marshal.SizeOf<WinTrustData>(), uiChoice = WtdUiNone, revocation = 0, unionChoice = WtdChoiceFile, file = file, stateAction = WtdStateVerify, providerFlags = WtdCacheOnly };
            Marshal.StructureToPtr(trust, data, false);
            var action = new Guid("00AAC56B-CD44-11d0-8CC2-00C04FC295EE");
            bool verified = WinVerifyTrust(IntPtr.Zero, ref action, data) == 0;
            trust = Marshal.PtrToStructure<WinTrustData>(data);
            if (trust.state != IntPtr.Zero)
            {
                trust.stateAction = WtdStateClose;
                Marshal.StructureToPtr(trust, data, false);
                _ = WinVerifyTrust(IntPtr.Zero, ref action, data);
            }
            return verified;
        }
        finally { Marshal.FreeHGlobal(data); Marshal.FreeHGlobal(file); Marshal.FreeCoTaskMem(wide); }
    }

    static int FindConnectedOwner(int port, int localPort)
    {
        const int limit = 8 * 1024 * 1024;
        int size = 0;
        if (GetExtendedTcpTable(IntPtr.Zero, ref size, false, AddressFamilyInet, TcpOwnerPidAll, 0) != 122 || size is < 4 or > limit) return 0;
        var memory = Marshal.AllocHGlobal(size);
        try
        {
            if (GetExtendedTcpTable(memory, ref size, false, AddressFamilyInet, TcpOwnerPidAll, 0) != 0) return 0;
            int count = Marshal.ReadInt32(memory);
            for (int i = 0; i < count; i++)
            {
                var row = memory + 4 + i * EntrySize;
                if (Marshal.ReadInt32(row) == TcpStateEstablished && Marshal.ReadInt32(row, 4) == 0x0100007F && Marshal.ReadInt32(row, 12) == 0x0100007F && BinaryPrimitives.ReverseEndianness(unchecked((ushort)Marshal.ReadInt32(row, 8))) == port && BinaryPrimitives.ReverseEndianness(unchecked((ushort)Marshal.ReadInt32(row, 16))) == localPort) return Marshal.ReadInt32(row, 20);
            }
            return 0;
        }
        finally { Marshal.FreeHGlobal(memory); }
    }

    [DllImport("iphlpapi.dll", ExactSpelling = true)]
    static extern uint GetExtendedTcpTable(IntPtr table, ref int size, [MarshalAs(UnmanagedType.Bool)] bool order, int family, int tableClass, uint reserved);

    internal static async ValueTask<Stream> OwnedSocket(Process process, int port, CancellationToken ct)
    {
        var socket = new Socket(AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp);
        try
        {
            await socket.ConnectAsync(new IPEndPoint(IPAddress.Loopback, port), ct);
            var localPort = ((IPEndPoint)socket.LocalEndPoint!).Port;
            if (process.HasExited || FindConnectedOwner(port, localPort) != process.Id) throw new IOException();
            return new NetworkStream(socket, ownsSocket: true);
        }
        catch { socket.Dispose(); throw; }
    }
}
