#!/usr/bin/env python3
"""Benchmark a pinned Microsoft VibeASR.cpp server on non-private WAV fixtures."""
import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import wave

PINS = {
    "vibeasr-vae-encoder-i8_s.gguf": "4941c82608c253ec066b5cc74d3dd11a5c8fef96cccbc5b87359ef0fe4338df6",
    "vibeasr-lm-i2_s-embed-q6_k.gguf": "fbe273d8dc2f2433bb25f849e19d77ea65aaa2188d12c20cee987ab6f321e002",
}
CONTEXT = "Microsoft Azure, Azure DevOps"
TIMING = re.compile(r"Audio: [\d.]+s .*? Total: ([\d.]+)ms")


def checked_model(directory, name):
    path = (directory / name).resolve(strict=True)
    with path.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if digest != PINS[name]:
        raise ValueError(f"Unexpected model checksum: {name}")
    return str(path)


def run(server, models, clips, threads, context):
    paths = [str(p.resolve(strict=True)) for p in clips]
    for path in paths:
        if len(path.encode("utf-8")) > 4000 or any(c in path for c in "\r\n"):
            raise ValueError("A WAV path cannot be serialized on the upstream protocol")
    args = [server, "--vae-model", models[0], "--lm-model", models[1],
            "-t", str(threads), "-c", "4096", "--max-tokens", "96", "--greedy",
            "--no-token-stream", "--prompt-format", "text"]
    if context:
        args += ["--context", context]
    # The first fixture warms the runtime; omit it from timing/accuracy metrics.
    completed = subprocess.run(
        args, input="\n".join([paths[0], *paths, "EXIT", ""]), capture_output=True,
        encoding="utf-8", errors="strict", timeout=600, check=True,
    )
    ready, sep, remainder = completed.stdout.replace("\r\n", "\n").partition("---READY---\n")
    blocks = remainder.split("\n---END---\n")
    texts = [b.strip() for b in blocks[:-1]]
    times = [float(t) for t in TIMING.findall(completed.stderr)]
    if not sep or ready.strip() or blocks[-1].strip() or len(texts) != len(paths) + 1 or len(times) != len(texts):
        raise ValueError("Unexpected server output; no result should be counted")
    if any("[ERROR]" in t for t in texts):
        raise ValueError("Upstream rejected a WAV fixture")
    for clip, text, ms in zip(clips, texts[1:], times[1:], strict=True):
        with wave.open(str(clip), "rb") as wav:
            duration = wav.getnframes() / wav.getframerate()
        yield {"clip": clip.name, "context": context, "asr_ms": ms,
               "audio_ms": round(duration * 1000), "text": text}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--server", required=True, type=pathlib.Path)
    ap.add_argument("--models", required=True, type=pathlib.Path)
    ap.add_argument("--threads", type=int, choices=range(1, 9), default=4)
    ap.add_argument("wavs", nargs="+", type=pathlib.Path)
    opts = ap.parse_args()
    if len(opts.wavs) > 100:
        ap.error("At most 100 WAV fixtures per run")
    models = [checked_model(opts.models, name) for name in PINS]
    path = str(opts.server.resolve(strict=True))
    for context in ("", CONTEXT):
        for row in run(path, models, opts.wavs, opts.threads, context):
            print(json.dumps(row, ensure_ascii=False), flush=True)


if __name__ == "__main__":
    main()
