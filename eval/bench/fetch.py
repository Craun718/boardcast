"""Fetch the public meeting test sets the benchmark uses, into a data folder outside the repository.

    python3 -I eval/bench/fetch.py <data dir> ami|ami-annotations|alimeeting|aishell4|fleurs-ja|reazonspeech [...]

Every file is checked against eval/bench/data.lock.json: a file listed there must match its size and SHA-256,
or the run fails; a file not yet listed is downloaded, hashed and added, so the first fetch pins what later
ones must find. Archives are unpacked and the audio the benchmark reads is cut to 16 kHz mono PCM16 by ffmpeg
(bitexact). An archive is deleted once it is unpacked, keeping the disk budget; its hash stays in the lock.

Licences (see eval/bench/README.md): AMI CC BY 4.0; AliMeeting, AISHELL-4 CC BY-SA 4.0; FLEURS CC BY 4.0 — these
may be published. ReazonSpeech (CDLA-Sharing-1.0, for JP Copyright Act Art. 30-4 only; accept its terms on
Hugging Face and set HF_TOKEN) is internal evaluation only, as are the Earnings-22 calls eval/asr already has.
"""

import hashlib
import json
import os
import subprocess
import sys
import tarfile
import time
import urllib.request
import zipfile
from pathlib import Path

LOCK = Path(__file__).resolve().parent / "data.lock.json"

AMI = "https://groups.inf.ed.ac.uk/ami/AMICorpusMirror/amicorpus"
# The full-corpus ASR partition's test meetings; IB4001, already in eval/asr, is in dev.
AMI_TEST = [f"{m}{s}" for m in ["ES2004", "IS1009", "TS3003", "EN2002"] for s in "abcd"]
# Scenario meetings in dev, for the board only (their reference transcripts, not their audio).
AMI_DEV_SCENARIO = [f"{m}{s}" for m in ["ES2011", "IS1008", "TS3004"] for s in "abcd"]

# The Parquet revision eval/asr/corpus.json already pins.
FLEURS_REV = "168de341b3db6859a9bac1c50a2ef5e3b47647e0"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def load_lock() -> dict:
    return json.loads(LOCK.read_text()) if LOCK.is_file() else {}


def save_lock(lock: dict) -> None:
    LOCK.write_text(json.dumps(dict(sorted(lock.items())), indent=1, ensure_ascii=False) + "\n")


def fetch(url: str, dest: Path, key: str, lock: dict) -> Path:
    """Download url to dest unless it is there and matches the lock; check and pin its hash."""
    dest.parent.mkdir(parents=True, exist_ok=True)
    pinned = lock.get(key)
    if dest.is_file() and pinned and dest.stat().st_size == pinned["bytes"] and sha256(dest) == pinned["sha256"]:
        return dest
    part = dest.with_name(dest.name + ".part")
    print(f"downloading {url}", flush=True)
    headers = {"User-Agent": "alcyo-bench"}
    token = os.environ.get("HF_TOKEN")
    if token and "huggingface.co" in url:
        headers["Authorization"] = f"Bearer {token}"
    for attempt in range(20):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=120) as r, open(part, "wb") as f:
                while block := r.read(1 << 20):
                    f.write(block)
            break
        except OSError as e:  # the AMI server answers 503 now and then
            if attempt == 19:
                raise
            print(f"  {e}; trying again", flush=True)
            time.sleep(min(120, 10 * (attempt + 1)))
    digest, size = sha256(part), part.stat().st_size
    if pinned and (pinned["sha256"] != digest or pinned["bytes"] != size):
        part.unlink()
        sys.exit(f"{key}: {url} changed upstream (sha256 {digest}, {size} bytes; the lock has {pinned})")
    part.rename(dest)
    lock[key] = {"url": url, "bytes": size, "sha256": digest}
    save_lock(lock)
    return dest


def to_wav(src: Path, dest: Path, channel: int | None = None) -> None:
    """16 kHz mono PCM16; `channel` picks one channel of a multichannel file instead of mixing."""
    if dest.is_file():
        return
    dest.parent.mkdir(parents=True, exist_ok=True)
    af = ["-af", f"pan=mono|c0=c{channel}"] if channel is not None else ["-ac", "1"]
    tmp = dest.with_name(dest.stem + ".part.wav")
    subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-i", str(src), *af, "-ar", "16000",
                    "-c:a", "pcm_s16le", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-map_metadata", "-1", str(tmp)],
                   check=True)
    tmp.rename(dest)


def ami(data: Path, lock: dict) -> None:
    for m in AMI_TEST:
        for kind, cond in [("Array1-01", "sdm"), ("Mix-Headset", "ihm-mix")]:
            raw = fetch(f"{AMI}/{m}/audio/{m}.{kind}.wav", data / "ami/raw" / f"{m}.{kind}.wav", f"ami/{m}.{kind}.wav", lock)
            to_wav(raw, data / "ami" / cond / f"{m}.wav")
            raw.unlink()


def ami_annotations(data: Path, lock: dict) -> None:
    z = fetch("https://groups.inf.ed.ac.uk/ami/AMICorpusAnnotations/ami_public_manual_1.6.2.zip",
              data / "ami/ami_public_manual_1.6.2.zip", "ami/ami_public_manual_1.6.2.zip", lock)
    out = data / "ami/annotations"
    if not out.is_dir():
        with zipfile.ZipFile(z) as f:
            f.extractall(out)


def untar(archive: Path, out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    with tarfile.open(archive) as t:
        t.extractall(out, filter="data")


def alimeeting(data: Path, lock: dict) -> None:
    root = data / "alimeeting"
    if not (root / "Test_Ali").is_dir():
        tgz = fetch("https://speech-lab-share-data.oss-cn-shanghai.aliyuncs.com/AliMeeting/openlr/Test_Ali.tar.gz",
                    root / "Test_Ali.tar.gz", "alimeeting/Test_Ali.tar.gz", lock)
        untar(tgz, root)
        tgz.unlink()
    far = sorted((root / "Test_Ali/Test_Ali_far/audio_dir").glob("*.wav"))
    for f in far:
        to_wav(f, root / "far-ch0" / f"{f.stem.split('_MS')[0]}.wav", channel=0)
    for f in far:
        f.unlink()
    # Headset recordings are not used: the app hears one microphone.
    import shutil
    shutil.rmtree(root / "Test_Ali/Test_Ali_near", ignore_errors=True)


def aishell4(data: Path, lock: dict) -> None:
    root = data / "aishell4"
    if not (root / "test").is_dir():
        tgz = fetch("https://openslr.trmal.net/resources/111/test.tar.gz", root / "test.tar.gz", "aishell4/test.tar.gz", lock)
        untar(tgz, root)
        tgz.unlink()
    flacs = sorted((root / "test/wav").glob("*.flac"))
    for f in flacs:
        to_wav(f, root / "ch0" / f"{f.stem}.wav", channel=0)
    for f in flacs:
        f.unlink()


def fleurs_ja(data: Path, lock: dict) -> None:
    import io

    import pyarrow.parquet as pq
    import soundfile

    root = data / "fleurs-ja"
    pq_path = fetch(f"https://huggingface.co/datasets/google/fleurs/resolve/{FLEURS_REV}/ja_jp/test/0000.parquet",
                    root / "test-0000.parquet", "fleurs-ja/test/0000.parquet", lock)
    refs = {}
    (root / "wav").mkdir(parents=True, exist_ok=True)
    for row in pq.read_table(pq_path).to_pylist():
        name = Path(row["audio"]["path"]).stem
        refs[name] = row["raw_transcription"]
        out = root / "wav" / f"{name}.wav"
        if not out.is_file():
            samples, rate = soundfile.read(io.BytesIO(row["audio"]["bytes"]))
            raw = root / "wav" / f"{name}.src.wav"
            soundfile.write(raw, samples, rate)
            to_wav(raw, out)
            raw.unlink()
    (root / "references.json").write_text(json.dumps(refs, ensure_ascii=False, indent=0))


def reazonspeech(data: Path, lock: dict) -> None:
    # Internal only, and only after accepting the dataset's terms on Hugging Face (HF_TOKEN).
    root = data / "reazonspeech"
    repo = "https://huggingface.co/datasets/japanese-asr/ja_asr.reazonspeech_test/resolve/main/data"
    for i in range(2):
        fetch(f"{repo}/test-0000{i}-of-00002.parquet", root / f"test-0000{i}-of-00002.parquet", f"reazonspeech/test-{i}.parquet", lock)


SETS = {"ami": ami, "ami-annotations": ami_annotations, "alimeeting": alimeeting, "aishell4": aishell4,
        "fleurs-ja": fleurs_ja, "reazonspeech": reazonspeech}

if __name__ == "__main__":
    if len(sys.argv) < 3 or any(s not in SETS for s in sys.argv[2:]):
        sys.exit(__doc__)
    data, lock = Path(sys.argv[1]).expanduser(), load_lock()
    for name in sys.argv[2:]:
        SETS[name](data, lock)
        print(f"{name}: ready", flush=True)
