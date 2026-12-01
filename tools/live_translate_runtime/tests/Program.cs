using Sig4a.LiveTranslation;
using System.Buffers.Binary;
using System.Text;
using System.Diagnostics;
using System.Text.Json;

if (args is ["--local-gemma-live-fixture"])
{
    await GemmaCaptionSmoke.Run();
    return;
}

if (args is ["--stuck-sampler"])
{
    // Test executable only: the real guard exit is called with a stuck decoder,
    // after a synthetic owner release marker. No WASAPI or model is loaded.
    Console.WriteLine("capture-owner-release-simulated");
    CheckTiming.RetireSampleOrExit(new TaskCompletionSource().Task);
    Console.WriteLine("unexpected-ack");
    return;
}

static void Check(bool condition) { if (!condition) throw new Exception("Unexpected protocol result."); }
static Protocol.Command Read(string input) => Protocol.Parse(Encoding.UTF8.GetBytes(input));
static void Invalid(Func<Protocol.Command> f)
{
    try { _ = f(); throw new Exception("Expected protocol rejection."); }
    catch (Exception ex) when (ex is FormatException or JsonException) { }
}

Check(Protocol.NormalizeAsr("THIS IS A TEST") == "This is a test");
Check(Protocol.NormalizeAsr("NASA AND I USE OCR") == "NASA and I use OCR");
Check(Protocol.NormalizeAsr("Mixed Case ASR") == "Mixed Case ASR");
Check(Protocol.NormalizeAsr("YES! I, TOO. I'M HERE") == "Yes! I, too. I'm here");
Check(Protocol.NormalizeAsr("\"NASA IS READY\"") == "\"NASA is ready\"");
Check(Protocol.NormalizeAsr("I’M READY") == "I’m ready");
Check(Protocol.NormalizeAsr("(I) AM READY") == "(I) am ready");

Check(Read("""{"v":1,"type":"list"}""").Type == "list");
Check(Read("""{"v":1,"type":"quit"}""").Type == "quit");
Check(Read("""{"v":1,"type":"start","source":"playback","session":12,"device_id":null,"translate":false}""").Device is null);
Check(Read("""{"v":1,"type":"start","source":"mic","session":12,"device_id":"selected","translate":true}""").Translate);
Check(Read("""{"v":1,"type":"stop","session":9007199254740991}""").Session == Protocol.SessionLimit);
foreach (string bad in new [] {
    """{"v":1,"type":"list","path":"stray"}""", """{"v":1,"type":"cloud"}""",
    """{"v":1,"v":1,"type":"list"}""", """{"v":1,"type":"stop","session":9007199254740992}""",
    """{"v":1,"type":"start","source":"mic","session":1,"device_id":null,"translate":true}""",
    """{"v":1,"type":"start","source":"playback","session":1,"device_id":null,"translate":"yes"}""",
    """{"v":1,"type":"start","source":"mic","session":1,"device_id":"\u0000","translate":true}"""
}) Invalid(() => Read(bad));

var multi = new Protocol.BoundedReader(new MemoryStream(Encoding.UTF8.GetBytes("first\nsecond\n")));
Check(Encoding.UTF8.GetString((await multi.Read())!.Value.Span) == "first");
Check(Encoding.UTF8.GetString((await multi.Read())!.Value.Span) == "second");
Check(await multi.Read() is null);
var max = new Protocol.BoundedReader(new MemoryStream(Encoding.UTF8.GetBytes(new string('x', Protocol.LineLimit) + "\n")));
Check((await max.Read())?.Length == Protocol.LineLimit);
foreach (var invalid in new[] { new string('x', Protocol.LineLimit + 1), "unterminated" })
{
    var reader = new Protocol.BoundedReader(new MemoryStream(Encoding.UTF8.GetBytes(invalid)));
    try { await reader.Read(); throw new Exception("Expected bounded reader rejection."); }
    catch (FormatException) { }
}
Console.WriteLine("Compiler-level protocol checks passed; no endpoints or inference exercised.");


Check(Read("""{"v":1,"type":"check_start","source":"mic","session":5,"device_id":"selected"}""") ==
    new Protocol.Command("check_start", 5, "mic", "selected"));
Check(Read("""{"v":1,"type":"check_stop","session":5}""").Type == "check_stop");
Invalid(() => Read("""{"v":1,"type":"check_start","source":"playback","session":5,"device_id":null,"translate":true}"""));
Invalid(() => Read("""{"v":1,"type":"check_start","source":"mic","session":5,"device_id":null}"""));
Invalid(() => Read("""{"v":1,"type":"check_stop","session":5,"source":"mic"}"""));
Invalid(() => Read("""{"v":1,"type":"check_stop","session":0}"""));
Check(CheckTiming.Meter(0, 1) == 0);
Check(CheckTiming.Meter(double.PositiveInfinity, 1) == 0);
Check(CheckTiming.Meter(double.NaN, 1) == 0);
Check(CheckTiming.Meter(1, 1) == 100);
Check(CheckTiming.Meter(.01, 1) is > 60 and < 70);
// Conformance vectors are float, PCM16, PCM24 and PCM32, with both shared use sites.
static byte[] StereoFloat(float left, float right)
{
    var bytes = new byte[8];
    BinaryPrimitives.WriteInt32LittleEndian(bytes, BitConverter.SingleToInt32Bits(left));
    BinaryPrimitives.WriteInt32LittleEndian(bytes.AsSpan(4), BitConverter.SingleToInt32Bits(right));
    return bytes;
}
static int InputMeter(float mono) => CheckTiming.Meter((double)mono * mono, 1);
Check(Read("""{"v":1,"type":"start","session":5,"source":"mic","device_id":"selected","translate":true,"gain_db":24}""").GainDb == 24);
Check(Read("""{"v":1,"type":"check_start","session":5,"source":"playback","device_id":null,"gain_db":6}""").GainDb == 6);
Check(Read("""{"v":1,"type":"check_start","session":5,"source":"playback","device_id":null}""").GainDb == 0);
foreach (var badGain in new[] {"null", "\"6\"", "-6", "5", "25", "6.0", "true"})
    Invalid(() => Read("{\"v\":1,\"type\":\"check_start\",\"session\":5,\"source\":\"playback\",\"device_id\":null,\"gain_db\":" + badGain + "}"));
Invalid(() => Read("""{"v":1,"type":"stop","session":5,"gain_db":0}"""));
Invalid(() => Read("""{"v":1,"type":"check_start","session":5,"source":"playback","device_id":null,"gain_db":6,"stray":true}"""));
float inPhase = AudioInput.ReadMono(StereoFloat(.1f, .1f), 4, true);
float oneSided = AudioInput.ReadMono(StereoFloat(.1f, 0), 4, true);
float opposite = AudioInput.ReadMono(StereoFloat(.1f, -.1f), 4, true);
Check(InputMeter(inPhase) == 67 && InputMeter(oneSided) == 57 && InputMeter(opposite) == 0);
Check(AudioInput.ReadMono(StereoFloat(float.NaN, .5f), 4, true) == .25f);
Check(AudioInput.ReadMono(StereoFloat(float.PositiveInfinity, float.NegativeInfinity), 4, true) == 0);
Check(AudioInput.ReadMono(new byte[] { 0, 64, 0, 0 }, 2, false) == .25f);
Check(AudioInput.ReadMono(new byte[] { 0, 0, 64, 0, 0, 192 }, 3, false) == 0);
Check(AudioInput.ReadMono(new byte[] { 0, 0, 0, 64, 0, 0, 0, 0 }, 4, false) == .25f);
Check(AudioInput.Boost(inPhase, AudioInput.Multiplier(0)) == inPhase);
Check(AudioInput.Boost(.01f, AudioInput.Multiplier(24)) is > .158f and < .16f);
Check(AudioInput.Boost(1f, AudioInput.Multiplier(24)) == 1);
Check(AudioInput.Boost(-1f, AudioInput.Multiplier(24)) == -1);
Check(AudioInput.Boost(opposite, AudioInput.Multiplier(24)) == 0);

using var cancelled = new ManualResetEvent(false);
using var driver = new ManualResetEvent(false);
// The callback intentionally never finishes until after the exact native five-second
// capture window has elapsed. Capture timing and release do not depend on it.
var delayedDecoder = new TaskCompletionSource();
var elapsed = System.Diagnostics.Stopwatch.StartNew();
Check(CheckTiming.WaitWindow(cancelled, driver) == WaitHandle.WaitTimeout);
Check(elapsed.Elapsed.TotalSeconds >= 4.8 && elapsed.Elapsed.TotalSeconds < 8);
Check(!delayedDecoder.Task.IsCompleted);
Check(!CheckTiming.CanReuseAfterSample(delayedDecoder.Task)); // must exit, not ACK/reuse
delayedDecoder.SetResult();
Check(CheckTiming.CanReuseAfterSample(delayedDecoder.Task));
long delayedStart = System.Diagnostics.Stopwatch.GetTimestamp() -
    (long)(System.Diagnostics.Stopwatch.Frequency * 2.0);
Check(CheckTiming.RemainingWindow(delayedStart) is >= 2850 and <= 3050);
long alreadyExpired = delayedStart - 4 * System.Diagnostics.Stopwatch.Frequency;
Check(CheckTiming.RemainingWindow(alreadyExpired) == 0);
cancelled.Set();
Check(CheckTiming.WaitWindow(cancelled, driver) == 0);
cancelled.Reset();
driver.Set();
Check(CheckTiming.WaitWindow(cancelled, driver) == 1);
Console.WriteLine("Audio check protocol, meter, independent window and early-stop primitives passed.");

var host = Environment.ProcessPath ?? throw new InvalidOperationException();
var childInfo = new ProcessStartInfo(host) { UseShellExecute = false, RedirectStandardOutput = true };
if (string.Equals(Path.GetFileNameWithoutExtension(host), "dotnet", StringComparison.OrdinalIgnoreCase))
    childInfo.ArgumentList.Add(typeof(Protocol).Assembly.Location);
childInfo.ArgumentList.Add("--stuck-sampler");
using var guardChild = Process.Start(childInfo) ?? throw new InvalidOperationException();
try
{
    var guardOutput = guardChild.StandardOutput.ReadToEndAsync();
    Check(guardChild.WaitForExit(5000));
    Check(guardChild.ExitCode == 3);
    Check((await guardOutput).Trim() == "capture-owner-release-simulated");
}
finally { if (!guardChild.HasExited) guardChild.Kill(entireProcessTree: true); }
Console.WriteLine("Stuck sampler subprocess used the production retirement decision: exited without ACK; no capture opened.");

await CaptionContextSmoke.Run();
await CaptionRecoverySmoke.Run();
