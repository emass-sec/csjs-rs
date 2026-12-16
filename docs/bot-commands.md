# The bot-command contract (S4-R R9, D35 (5))

How a native (Rust) game drives its bots without the legacy hooks. Adopted by the owner, D35 (5): deterministic
scheduling, no legacy hooks. Implemented in the engine at S4-R; the native bots themselves are S5.8.

## The contract

- The game adds a bot with `Context::create_fake_client` (`SV_FakeConnect`) and keeps its own list of bots. The flag
  cannot be the list: ReGameDLL's `CBasePlayer::Spawn` clears `FL_FAKECLIENT` (`dlls/player.cpp:5795`).
- Each frame, right after `Game::start_frame`, the engine asks `Game::bot_commands` and gets the commands to run as
  data, a `Vec<(ClientId, BotMove)>` in the order given (`crates/csrs-game/src/game.rs`).
- The engine runs each command as `pfnRunPlayerMove` does (`crates/csrs-engine/src/bot.rs`, `sv_game.c:3795-3829`):
  - the client's `timebase` is set;
  - the seed is drawn before the clock gate, so a refused command still takes its step of the generator;
  - `SV_RunCmd` runs, from `CmdStart` to `CmdEnd`, with the game's events called back normally (not nested).
  - A command for a slot with no spawned fake client is not run and is reported on the console.
- The step is in `phys::physics` (`crates/csrs-engine/src/phys.rs`), after `StartFrame` and before entity physics.
  That is where C's bots run: `StartFrame` → `TheBots->StartFrame()` (`dlls/client.cpp:3965-3989`, the bots at `:3981`), before
  `SV_Physics` moves the entities.
- A hosted library is never asked: it runs its own bots through `pfnRunPlayerMove`, and that path is unchanged.
  `Context::run_player_move` stays a compatibility call, refused without the legacy hooks.

## Where it differs from C (recorded, by design)

1. **All bots decide before any moves.** In C each bot's update decides and then runs its own command
   (`game_shared/bot/bot.cpp:298`), so a later bot sees an earlier bot already moved. Under the contract every
   bot decides from the same state, and then the commands run in the order given.
2. **Game work after the bots in `StartFrame`.** C runs the tutor and `EndFrame` (`CTriggerSetOriginManager`) after
   the bots (`dlls/client.cpp:3985`, `:3988`). Under the contract they run in `start_frame`, before the bots. A native
   game has no tutor (S5 scope); whether the trigger update reads anything a bot command changes was not checked.

Neither difference affects S5.8's check. Bots are compared with C by behaviour within agreed limits, not call for call
(`BUILD-PLAN.md` S5). If a scenario ever needs C's interleaving, the natural extension is for `bot_commands` to be
asked once per bot. That has not been built.

## Verified

- `crates/csrs-game-synth/tests/bots.rs`, `a_native_bot_walks_by_the_bot_command_contract`. A synthetic native game
  (no legacy hooks) names its bot and returns one forward command a frame. Over 300 frames the bot walks, and its
  commands go through the clock gate as C's bots' do. Each frame runs `StartFrame`, then the contract step, then
  `CmdStart`, and no command is refused. A second run gives the same position, command count and generator state
  [verified, ran].
- The existing fake-client tests still pass in the same file, and the hosted-library suite runs bots through
  `RunPlayerMove` as before (`gamedll-m1.sh` zBot steps) [the suite rerun is listed in the matrix evidence].
