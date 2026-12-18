# text-parity (S4 task 3b)

**Question.** Does `csrs-text` (the tokenizer `COM_ParseFileSafe` with its flags, `Q_atoi`, `Q_atof`, `Q_atov`) give
exactly what the engine's own `public/crtlib.c` gives, built as the SSE2 reference engine builds it?

**Method.** `crates/csrs-text/examples/text_parity.rs gen` writes a corpus of texts: random ones weighted toward the bytes
the rules depend on (quotes, braces, comments, signs, dots, `0x`, `'c'`, NUL), and with `--maps` the entity lump of every
map plus each of its quoted values. `harness.c` links the engine's `crtlib.c`, compiled by `run.sh` with the SSE2 reference
flags in `csrs-ref-build` (no network, engine source read-only). It answers every record: the three number parsers, and
the token stream under eight (flags, buffer size) settings, including buffers of 1, 2 and 4 bytes. `text_parity check`
answers the same corpus with `csrs-text` and compares every value bit for bit.

**Command.**
```sh
GD=~/path/to/game-data
MOUNT="src=$GD,dst=/data,readonly" scripts/cargo.sh run --release -p csrs-text --example text_parity -- \
  gen private/s4/text-parity/corpus.bin --random 300000 --maps /data/cstrike/maps --maps /data/valve/maps
experiments/text-parity/run.sh private/s4/text-parity/corpus.bin private/s4/text-parity/answers.bin
scripts/cargo.sh run --release -p csrs-text --example text_parity -- \
  check private/s4/text-parity/corpus.bin private/s4/text-parity/answers.bin
```
The corpus holds game text, so it stays in `private/` (gitignored).

**Result (2026-12-11) [verified, ran].** 935,670 records (300,000 random, plus the entity lumps and values of all 150 maps):
4,678,350 number results and 25,223,279 tokens, **0 differences**. Flipping one bit of one `atof` answer is reported as
1 difference, so the check is not vacuous.
