"""The Whisper baseline: hears recordings with faster-whisper and writes what `asr-eval hear` writes, so
score.py scores both the same way.

    python3 -I eval/bench/whisper.py <large-v3-turbo|large-v3> <language> <output dir> <recording.wav>... [--cpu]

Long-form transcription with Whisper's own speech detection (Silero, faster-whisper's defaults), beam 5,
the language given rather than detected, fp16 on the GPU (int8 with --cpu). No speakers. The model's Hugging
Face repository and revision go into every file. A recording already written is skipped.
"""

import json
import sys
import time
from pathlib import Path

# CTranslate2 conversions of OpenAI's weights (MIT), pinned to a revision.
REPOS = {"large-v3-turbo": ("dropbox-dash/faster-whisper-large-v3-turbo", "0a363e9161cbc7ed1431c9597a8ceaf0c4f78fcf"),
         "large-v3": ("Systran/faster-whisper-large-v3", "edaa852ec7e145841d8ffdb056a99866b5f0a478")}


FILES = ["config.json", "model.bin", "preprocessor_config.json", "tokenizer.json", "vocabulary.json"]


def download(repo: str, revision: str) -> str:
    """The model's files at that revision, fetched once into ~/.cache/alcyo-bench/models/whisper."""
    import urllib.request

    root = Path.home() / ".cache/alcyo-bench/models/whisper" / repo.replace("/", "--") / revision
    root.mkdir(parents=True, exist_ok=True)
    for name in FILES:
        dest = root / name
        if not dest.is_file():
            part = dest.with_name(name + ".part")
            urllib.request.urlretrieve(f"https://huggingface.co/{repo}/resolve/{revision}/{name}", part)
            part.rename(dest)
    return str(root)


def main() -> None:
    args = [a for a in sys.argv[1:] if a != "--cpu"]
    cpu = "--cpu" in sys.argv
    if len(args) < 4 or args[0] not in REPOS:
        sys.exit(__doc__)
    name, language, out, files = args[0], args[1], Path(args[2]), [Path(f) for f in args[3:]]
    from faster_whisper import WhisperModel

    repo, revision = REPOS[name]
    path = download(repo, revision)
    model = WhisperModel(path, device="cpu" if cpu else "cuda", compute_type="int8" if cpu else "float16", cpu_threads=4)
    out.mkdir(parents=True, exist_ok=True)
    for f in files:
        dest = out / f"{f.stem}.json"
        if dest.is_file():
            continue
        started = time.monotonic()
        segments, info = model.transcribe(str(f), language=language, beam_size=5, vad_filter=True)
        sentences = [{"start": s.start, "end": s.end, "text": s.text.strip(), "speaker": None} for s in segments]
        elapsed = time.monotonic() - started
        result = {"file": f.name, "engine": f"whisper-{name}", "model": repo, "revision": revision,
                  "device": "cpu-int8" if cpu else "cuda-fp16", "duration": info.duration, "elapsed": elapsed,
                  "rtf": elapsed / info.duration if info.duration else None, "sentences": sentences}
        tmp = dest.with_suffix(".json.part")
        tmp.write_text(json.dumps(result, ensure_ascii=False, indent=1))
        tmp.rename(dest)
        print(f"{f.stem}: {len(sentences)} segments, RTF {result['rtf']:.3f}", flush=True)


if __name__ == "__main__":
    main()
