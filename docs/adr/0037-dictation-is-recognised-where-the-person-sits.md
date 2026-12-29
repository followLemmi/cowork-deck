---
status: Accepted
date: 2026-12-29
deciders:
  - evgenykharetski
---

# ADR-0037 — What is dictated is recognised on a machine of the person's own

Settles #606. Uses the sidecar of [ADR-0003](0003-memory-is-a-ported-indexer-in-a-sidecar.md) and downloads a model as
[ADR-0005](0005-the-model-is-verified-by-a-probe-not-a-hash.md) has it.

## Context

A session is given several tasks at once, in the words they come to mind in. Those are faster said than typed. They
are said in Russian with English terms among them, and with names that only this project has, such as those of its
branches.

A cloud service would hear it well and would be sent everything said near the microphone. A system's own dictation is
not there on Linux and does not know the terms.

## Decision

**The sound does not leave the person's machines, and is not written to a disk.** A recorder of the system gives samples to a
process that has the model, both started when the person begins to speak and gone when the words are there.

**The model is GigaAM v4**, with whole-number weights: 253 MB, MIT. Its authors measure 6% of words wrong over their
Russian sets and 7% over English ones, and it writes punctuation. The model is loaded while the person speaks, so the words
of a sentence are there about half a second after its end, on a desktop computer of 2019. Parakeet TDT v3 was the other candidate: 660 MB, CC-BY, and no
better by the numbers published for it. The two were not compared on the same recordings.

**A phone sends what it hears to the machine it looks at.** The model is too much for a page on a phone, and its
keyboard knows neither the terms nor the branches. The page records, only while the person speaks, and the samples go
piece by piece over the same end-to-end encrypted connection as everything else, so the relay between them has none of
it. A piece is sent again until it has arrived, and the words can be asked for twice: a phone loses its connection all
the time.

**It is a part of `cowork_memory`**, which has ONNX Runtime in it already. A second program would be that runtime once
more, and little else.

**A list of terms and the project's branches put the spelling right.** The model writes a term as it is said, in
Cyrillic. The runtime has no way to be told of words beforehand, so they are found in the text afterwards by their
sound. It is done only where a sentence is unlikely to mean something else: a branch with a name of one word is one
only after the word "branch".

**The text goes into the composer and is never sent by itself.** It is a draft with mistakes in it.

**A microphone is for who sits at its machine.** A paired device that asks for it is refused, and a recording that its
window has stopped asking about is ended within ten seconds and thrown away.

## Consequences

- With a session on another machine, the microphone and the model are here, and only the names of branches come from
  there.
- A minute said on a phone is 2.6 MB sent. The machine it looks at needs the model, and the phone asks before it is
  downloaded there.
- On macOS there is no recorder to start, and the button says so. It takes the microphone's permission of the app
  itself, and somebody with a Mac to try it.
- A term that is missing from the list is added to it, in `hearing/words.rs`.
