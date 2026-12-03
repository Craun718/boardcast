# Benchmark on public meeting corpora

How well Alcyo hears meetings and how useful the board it draws is, on public test sets, with baselines. The
regression evaluations in `eval/asr` and `eval/*.json` stay the CI gate; this is the larger, slower measurement
behind any published number. The data lives outside the repository (`~/.cache/alcyo-bench/data`, about 15 GB);
`data.lock.json` pins every file by size and SHA-256.

```sh
B=~/.cache/alcyo-bench; P="$B/venv/bin/python -I"                     # uv venv; see "Python" below
$P eval/bench/fetch.py $B/data ami ami-annotations alimeeting aishell4 fleurs-ja
$P eval/bench/refs.py  $B/data ami                                      # and alimeeting, aishell4, fleurs-ja

# Hearing: Alcyo as shipped (speech detection, routed recognizers, speakers told apart), then Whisper
target/release/asr-eval hear . $B/data/ami/sdm/*.wav --output $B/runs/alcyo/ami-sdm
$P eval/bench/whisper.py large-v3-turbo en $B/runs/whisper-turbo/ami-sdm $B/data/ami/sdm/*.wav
$P eval/bench/score.py $B/data ami en $B/runs/alcyo/ami-sdm alcyo        # tcORC/ORC/cpWER, DER, JER, 95% CI

# The board: AMI meetings drawn as the app draws them, judged against the meetings' own summaries
$P eval/bench/ami_cases.py $B/data reference $B/board/ami-reference.json
$P eval/bench/ami_cases.py $B/data gold $B/board/ami-gold.json
target/release/alcyo-tools agent-eval . run.json --cases $B/board/ami-reference.json --turns --summary --llm http://127.0.0.1:8091
$P eval/bench/judge.py prepare run.json $B/board/ami-reference.json $B/board/ami-gold.json requests.jsonl
target/release/alcyo-tools ask requests.jsonl replies.jsonl --saved --workers 4
$P eval/bench/judge.py score run.json $B/board/ami-reference.json $B/board/ami-gold.json replies.jsonl judged.json
$P eval/bench/review.py make judged.json $B/board/ami-reference.json review IS1009c TS3004c   # a person checks the judge
```

`sh eval/bench/latency-mac.sh` measures the headline latency on a Mac in one command.

## What is measured

- **Words**: tcORC-WER (CER for Chinese and Japanese) with meeteval, the headline for meetings: every reference
  turn is matched to the app's single stream of sentences, words within 5 s of their time. ORC-WER without the
  time limit, and cpWER, which also needs the app's speaker labels right. Text normalised as
  `crates/asr-eval/src/score.rs` does. Plain WER/CER for single utterances.
- **Speakers**: DER and JER with pyannote.metrics, 0.25 s collar, overlap scored (and left out, as a second
  figure), within the span the reference covers. AMI references are each speaker's word times, joined across
  gaps under 0.5 s; AliMeeting and AISHELL-4 their TextGrid intervals.
- **The board**: of the decisions and actions in AMI's abstractive summaries, how many the final board (and the
  board with the app's summary) states — covered, partly, missing — and how many board items the manual
  transcript does not support; asked of a model with the fixed rubric in `judge.py`. The judge's verdicts on a
  sample are checked by a person (`review.py`), and agreement is reported as Cohen's kappa. Structure (topics,
  depth, duplicates, words on the board against words said) is counted, and when items appear is replayed from
  each step's timing.

Every rate comes with a 95% bootstrap interval over recordings or meetings. Nothing is averaged across languages.

## Data and licences

| Set | Used for | Licence | Publish numbers? |
|---|---|---|---|
| AMI Meeting Corpus, test (ES2004, IS1009, TS3003, EN2002) and dev scenario meetings (ES2011, IS1008, TS3004), SDM and Mix-Headset audio, manual annotations 1.6.2 | words, speakers, board | CC BY 4.0 | yes |
| AliMeeting Test_Ali (20 sessions, far-field channel 0) | words, speakers | CC BY-SA 4.0 | yes |
| AISHELL-4 test (channel 0) | words, speakers | CC BY-SA 4.0 | yes |
| FLEURS ja_jp test | words (read speech, not meetings) | CC BY 4.0 | yes |
| Earnings-22 | words | transcripts CC BY-SA 4.0; the audio has no licence | internal only |
| ReazonSpeech test | words | CDLA-Sharing-1.0, for JP Copyright Act Art. 30-4 only | internal only |

AMI's scenario meetings are role-played design meetings. Parakeet was trained with AMI's training meetings and
ReazonSpeech's recognizer on ReazonSpeech; test sets are held out by their publishers, but the in-domain models
are favoured. When the judge is one of the models whose boards it judges, that bias is stated with its numbers.

## Python

`uv venv -p 3.12 ~/.cache/alcyo-bench/venv` and `uv pip install meeteval==0.4.1 pyannote.metrics==3.2.1
faster-whisper==1.1.1 av==13.1.0 nvidia-cublas-cu12==12.4.5.8 nvidia-cudnn-cu12==9.1.0.70 soundfile pyarrow "huggingface_hub<1"`.
Every script runs with `-I` and reads downloads only as data.
