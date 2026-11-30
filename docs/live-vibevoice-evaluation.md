# VibeVoice evaluation for Live Translate

The experimental goal is to replace the **English recognizer**, not the Vietnamese translator. The existing local Gemma and caption correlation protocol stay in place. No meeting audio should cross the machine boundary, be written to a temporary recording, or be retained.

## Two Microsoft runtimes, different behavior

- [VibeVoice-ASR-Streaming](https://github.com/microsoft/VibeVoice/blob/main/docs/vibevoice-asr-streaming.md) is true streaming with model state across chunks. Microsoft's documented setup uses the NVIDIA/PyTorch environment and the 7B checkpoint; this is not an ordinary Windows CPU installation.
- [VibeVoice-ASR-BitNet](https://github.com/microsoft/VibeASR.cpp) is the smaller 1.5B-class CPU approximation. Its persistent `asr_stream_server` loads once and decodes each completed audio file independently. It can stream output tokens, but that is not continuous model-state streaming across incoming microphone chunks. The upstream path-only interface is for benchmarking non-private fixture WAVs; it must not be used to write real user audio to disk.

## Reproduce the CPU gate

1. Build `asr_stream_server` at Microsoft VibeASR.cpp revision `c4334009c88060f86cdbbd684b62662f710b6c20` with its pinned submodules. Use GCC or Clang per the upstream Windows build instructions.
2. Download only the two quantized GGUF files from [Microsoft's pinned weights](https://huggingface.co/microsoft/VibeVoice-ASR-BitNet/tree/66e78021ab8f5f06133d1ab421ba4d348bda97c9). The probe verifies both SHA-256 digests.
3. From the repository root, use Python 3.11+:

   ```sh
   python tools/live_translate_runtime/bench/compare_vibevoice.py \
     --server /path/to/asr_stream_server --models /path/to/models \
     --threads 4 /path/to/non-private-fixtures/*.wav
   ```

   A persistent process is started per variant (no hint, then limited phrase context); the first file is repeated as a warm-up. The per-clip results are ASR compute time only, excluding startup, audio collection, Windows capture, and Gemma. Compare the exact names and meaning on identical speech, plus a genuine-name control and silence. Do not publish real transcript text.

## Gate result: do not switch the default

Tested the pinned Microsoft binary and two SHA-verified GGUF files on a Linux
AMD EPYC 9V74 compute host, 4 inference threads, greedy decoding, 96 output
tokens, with the same 16 Flite WAVs used for the Azure/Asher Sherpa check and a
3-second silence control. The two actual downloads totaled 1,695,957,664 bytes.
The unquantized streaming 7B weights published at Hugging Face revision
`60d858b518b4e19d404af3737f848fc185b30177` total 17,348,198,658 bytes; download
size is not the same as VRAM requirement. That variant was not run.

| Recognizer | Exact Microsoft Azure | Exact Azure DevOps | Genuine name Asher | Full Thursday control | Empty silence |
| --- | ---: | ---: | ---: | ---: | ---: |
| Shipped Sherpa greedy | 0/4 | 0/4 | 2/4 | 1/4 | Not measured here |
| Sherpa with phrase hints | 1/4 | 3/4 | 2/4 | 2/4 | Not measured here |
| Microsoft BitNet, no context | 2/4 | 1/4 | 0/4 | 1/4 | 1/1 |
| Microsoft BitNet, phrase context | 2/4 | 3/4 | 0/4 | 3/4 | 0/1 |

Term columns score the term rather than the complete sentence, ignoring case.
For instance, the contextual BitNet run scored Azure DevOps in three voices
but one of those three changed the rest of the sentence substantially. It
also emitted nonempty text on silence (the no-context variant did not). The
no-context run heard one “Microsoft Azure” as “micro soft Asher”, so changing
vendors alone did not remove the bug. The BitNet warm median compute time was
1.35 s on the 16 clips (about 1.00 to 1.75 s per clip across both variants),
not the end-of-speech to visible Vietnamese caption delay. Linux fixture
inference is not evidence of Windows capture, playback, or meeting accuracy.

Keep Phase 2 gated. If revisiting BitNet, require explicit voice activity gating
and a controlled, in-memory adapter; no text may be emitted on silence. The
preferred alternative to evaluate is Microsoft's actual streaming checkpoint
on a compatible NVIDIA machine using the same public or self-read tests.
Neither candidate is integrated in the app by this change.

### Fixture recipe

Generate mono 16 kHz PCM WAVs with FFmpeg's `flite` audio filter, once each
for voices `awb`, `kal`, `rms`, and `slt`. The texts are: “We deployed it to
Microsoft Azure”; “The pipeline runs in Azure DevOps”; “Asher will review the
ticket”; “The team will meet on Thursday at four”. For example:

```sh
ffmpeg -f lavfi -i 'flite=text=The pipeline runs in Azure DevOps:voice=rms' \
  -ac 1 -ar 16000 rms_devops.wav
ffmpeg -f lavfi -i 'anullsrc=r=16000:cl=mono' -t 3 -c:a pcm_s16le silence.wav
```
