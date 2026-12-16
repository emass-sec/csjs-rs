# mixed-grenade-spike (S4-R R9, review section 10.3)

**Question.** Can a native (Rust) entity live in the same world as ReGameDLL's C++ entities? The review's hard case:
one native entity inside a grenade's blast radius, beside a C++ player. The review predicted that the mixed world
fails it. The owner approved a limited spike to verify this, and no C++ object-layout layer.

**Method.**
- `crates/csrs-gamedll/tests/mixed_grenade_spike.rs` (ignored unless run by name). ReGameDLL is hosted as in
  `objectives.rs`, on `de_dust2` with two headless clients. The counter-terrorist throws a high-explosive grenade at
  the terrorist, who is placed 200 units away.
- Before the throw, the engine makes one entity through the native interface (`Engine::with_native`), 40 units to
  the terrorist's side and out of the line of the throw: 32x32x72 box, damageable (`takedamage` 1), 100 health,
  `MOVETYPE_NONE`. No C++ object stands behind its edict (no private data), which is what a Rust entity in a mixed
  world would be. Variant 1: the entity is solid (`SOLID_BBOX`), as a Rust player or crate would be. Variant 2: it is
  not solid, so that no trace can hit it. Variant 0: no native entity, the baseline.
- Observed: the health of the players and of the native entity; the game log; and, in the explosion frame, how many
  times the game called `pfnFindEntityInSphere` (the adapter's call count), against the entities the engine finds
  in the sphere the blast walks. The blast is 350 units (3.5 times the damage of 100, `basemonster.cpp:555-556`)
  around the grenade's origin raised 1 unit (`combat.cpp:258`).
- For the crash, the same test under memcheck (`csrs-valgrind`, as `experiments/valgrind`), which names the faulting
  frame by the library's own symbols. Nothing was disassembled.

**Command** (i686, in `csrs-rust-i686`, the x87 library, `MALLOC_PERTURB_=255`, tcache off as `gamedll-m1.sh`):
```sh
# CSRS_SPIKE_NATIVE=0|1|2, CSRS_GAMEDLL, GAME_DATA, CSRS_FS_STDIO as scripts/gamedll-m1.sh's run()
cargo test -p csrs-gamedll --target i686-unknown-linux-gnu --test mixed_grenade_spike -- --ignored --nocapture
```

**Result** (2026-12-16) [verified, ran]:
- **Variant 0 (baseline):** the terrorist 100 → 17 health (the game logs damage 83), and the thrower hurts itself
  (31). The blast's walk made **33** `pfnFindEntityInSphere` calls for the **32** entities in its sphere: all of
  them, plus the final empty answer.
- **Variant 1 (a solid native entity): the server dies** (SIGSEGV) before the grenade is thrown. memcheck: an
  invalid read of address 0x4 in `CBasePlayer::UpdateStatusBar`, from `PreThink` in the client's command. The game
  traces along each player's view every frame, and for a hit edict it takes `CBaseEntity::Instance(tr.pHit)` and
  calls through it without a null test (`dlls/player.cpp:8271-8274`). A player only has to look at the native entity.
- **Variant 2 (the same entity, not solid): no crash, but the blast stops at it.** The players take exactly the
  baseline damage (83 and 31), because their slots come first. The native entity keeps 100 health. The walk made
  **27** calls, and the native entity is the **27th** entity in the sphere (slot 94). The game's loop ends at the
  first edict with no C++ object (`combat.cpp:264`, `UTIL_FindEntityInSphere` returns null there, `util.cpp:283`),
  so the six entities after it in slot order (the grenade itself, slot 95, and slots 98-102) were never visited.
  Any damageable C++ entity in a later slot would be missed.
- By reading: 11 places in ReGameDLL take the C++ object of a trace's hit edict (`CBaseEntity::Instance(tr.pHit)`;
  among them `FireBullets` at `cbase.cpp:1100`, `:1246`, `:1427`), and 13 call `UTIL_FindEntityInSphere`. Not each
  was checked for a null test [read, counted].

**Conclusion.** The review's prediction holds, and the failure comes earlier than it predicted. A solid native
entity crashes the C++ game as soon as a player looks at it. A non-solid one cannot be damaged by the game, and it
hides every later entity from the game's area loops. A mixed world would need a C++-layout object behind every native
edict, which the owner ruled out. This supports the side-by-side S5 (D35 (3)): `csrs-rules` as a pure Rust game, with
ReGameDLL kept as a reference in its own run.

**Limits.** One map, one grenade, one placement. Variant 1's crash depends on a player looking at the entity, so a
native entity out of every player's view would last longer. That is not a remedy.
