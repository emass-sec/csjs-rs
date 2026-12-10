# delta-oracle (S3 task 4)

**Question.** Does `crates/csrs-delta` encode and decode exactly like the engine's own delta code: the
same `svc_deltatable` bits from a `delta.lst`, the same bits for every structure update, the same decoded
bytes, the same `Delta_TestBaseline` counts, including clamping, unsigned spill, multipliers, time windows,
strings, encoders and baseline offsets?

**Method.**
- `oracle.c` is our own command-line driver. It links against the engine's **unmodified** `net_encode.c`,
  `net_buffer.c` and `public/crtlib.c`, compiled read-only from the fork. It contains only calls into them and
  the stubs they need: console, errors (`longjmp`, printed as `ERR`), memory (grown memory zeroed), loading
  the `delta.lst` named by `INIT`, and a few globals. The command list is at the top of the file.
- `build.sh` compiles it twice in `csrs-ref-build` (GCC 12.2, no network, as the host user):
  - `oracle-x87`: the reference server engine's flags (`-m32 -O3 -march=pentium-m -mtune=core2`);
  - `oracle-sse2`: the same plus the SSE2 reference's IEEE flags (D14), the strict numeric baseline.
  - Difference from the engine build: `XASH_DEDICATED` is off, so the client readers are compiled in.
- `crates/csrs-delta/tests/oracle.rs` drives both builds through pipes. It is skipped when they are not built.
  1. **Tables.** The `svc_deltatable` bit stream from Rust and C, compared byte for byte. It is read back into
     Rust `ClientTables`, and into a second C process with `PARSETABLES`. That process is the "client": it
     decodes with tables built from the wire. A separate process is needed because `Delta_Shutdown` drops the
     registered encoders.
  2. **Structures.** Random usercmd, event, movevars, clientdata and weapon updates. The values are biased to
     clamping limits, ±0, NaN, infinities, quantization steps and one ulp either side of them, and strings
     containing `%`. Each update is encoded by Rust and by C and compared, bit count and bytes, including the
     pad bits of the last byte. Then both decode it, and the bits used and every byte of the result are
     compared.
  3. **Entities.** Normal, player, static and beam updates: forced and not forced, removals, entity-type
     changes. Baseline offsets are −64..63; positive ones resolve through a ring loaded into both. The
     game encoders unset random field lists (`UNSET`, mirrored by `csrs_delta::UnsetList`).
  4. **`Delta_TestBaseline`** on random pairs.

**Commands.**
```sh
experiments/delta-oracle/build.sh                      # target/delta-oracle/oracle-x87, oracle-sse2
scripts/cargo.sh test -p csrs-delta --test oracle -- --nocapture
# with the server's delta.lst, read in place (never copied into the repository):
MOUNT="src=<game data>/cstrike,dst=/data,readonly" scripts/cargo.sh test -p csrs-delta --test oracle -- --nocapture
```

**Result** (2026-12-09) [verified, run]:
- `SIZES` 52 72 160 476 88 340 (usercmd, event, movevars, clientdata, weapon, entity), equal to
  `csrs_delta::layout`.
- The cstrike `delta.lst`: 11,920 bits of `svc_deltatable` from both, byte for byte. Client tables built from
  them are equal, in Rust and in C.
- **7,631 random cases with the real `delta.lst` and 7,613 with the synthetic fixture match the SSE2 build
  exactly**: every encoded byte, every decoded byte, every bit count, every `Delta_TestBaseline` count.
- The x87 build differs from the SSE2 build in 159 encodes and 2 decodes (real tables), and in 575 and 5
  (fixture). These are out-of-range and large float conversions, where x87 and SSE2 differ (D14). They are
  printed as diagnostics, not failed.
- Mistakes found on the way, all in the test harness, none in the codec:
  - the driver splits a line into at most 64 tokens, so the ring holds 60 states;
  - `PARSETABLES` in the encoding process dropped its encoders, which is why the client is a second process;
  - a positive baseline offset must be encoded against the state it names.
