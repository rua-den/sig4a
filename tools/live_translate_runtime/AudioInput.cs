using System.Buffers.Binary;

static class AudioInput
{
    internal const int MaxGainDb = 24;
    internal static bool ValidGain(int db) => db is >= 0 and <= MaxGainDb && db % 6 == 0;
    internal static float Multiplier(int db) => MathF.Pow(10f, db / 20f);

    // The meter and recognizer use the same normalized, averaged mono input.
    internal static float ReadMono(ReadOnlySpan<byte> input, int width, bool floating)
    {
        double sum = 0;
        for (int offset = 0; offset < input.Length; offset += width)
        {
            var bytes = input.Slice(offset, width);
            float n = floating ? BitConverter.Int32BitsToSingle(BinaryPrimitives.ReadInt32LittleEndian(bytes))
                : width switch
                {
                    2 => BinaryPrimitives.ReadInt16LittleEndian(bytes) / 32768f,
                    3 => (bytes[0] | bytes[1] << 8 | ((sbyte)bytes[2] << 16)) / 8388608f,
                    _ => BinaryPrimitives.ReadInt32LittleEndian(bytes) / 2147483648f
                };
            if (float.IsFinite(n)) sum += Math.Clamp(n, -1f, 1f);
        }
        return (float)(sum / (input.Length / width));
    }

    internal static float Boost(float mono, float gain) => Math.Clamp(mono * gain, -1f, 1f);
}
