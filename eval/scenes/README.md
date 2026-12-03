# Scene eval sets (#389)

Meetings of each scene pack's kind, scored like the rest of `eval/`: `agent-eval <root> out.json --set scenes`.
Every case names its `scene`. All cases were written for Alcyo in-house: there is no openly licensed classroom
transcript that allows commercial use, so the Education set is our own, and so are the English ones.

The ship gate of #389: a pack ships only if it improves its own scene and costs at most 0.02 F1 elsewhere.

```sh
# Its own scene, with and without the pack
alcyo-tools agent-eval . own.json --set scenes --scene own --saved
alcyo-tools agent-eval . none.json --set scenes --saved
# The other meetings, drawn in every pack but their own (case ids become <id>@<pack>)
alcyo-tools agent-eval . wrong.json --set dev --wrong-scene --saved
alcyo-tools agent-eval . base.json --set dev --saved
```

Two cases check that a pack's terms stay hints: `edu-ski-not-chemistry` (滑雪 is not 化学) and
`eng-thread-not-ready` (现成 is not 线程) forbid the word a rewriting glossary would have made.
