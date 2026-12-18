// SPDX-License-Identifier: GPL-3.0-or-later
//! The console command buffer (S4 task 9): `Cbuf_AddText`, `Cbuf_Execute` and `Cmd_ExecuteString`
//! (`engine/common/cmd.c`), for what a server with bots runs through it:
//! - the game's `SERVER_COMMAND("exec game_init.cfg\n"); SERVER_EXECUTE();` in `GameDLLInit` (`dlls/game.cpp:506-507`),
//!   which is where `bot_enable` must be set before the game decides whether bots exist (`regamedll.cpp:35`);
//! - the game's `exec game.cfg` at each rules install (`gamerules.cpp:136-137`), its `kick` commands (the bot manager's
//!   quota, `cs_bot_manager.cpp:455`, `:1644`), and the commands it registered (`bot_add`, `bot_kick`, ...);
//! - console lines from the host between frames (`Host_GetCommands`, `host.c:605-613`: each line added, then the
//!   buffer run).
//!
//! **When the buffer runs.** Only at those points, as in the C dedicated server: `Cbuf_Execute` is called by the
//! game's `ServerExecute`, after each console line, and at start-up; never by the frame itself. A command the game
//! queues without `ServerExecute` (a `kick`) waits for the next of them. [verified: `host.c`, `sv_game.c:2321-2337`;
//! no other `Cbuf_Execute` on the dedicated server's path]
//!
//! **Order of lookup** (`Cmd_ExecuteStringWithPrivilegeCheck`, `cmd.c:863-960`): commands, then cvars, then
//! "Unknown command". The engine's commands and the game's share one namespace (`BaseCmd_FindAll`, names compared
//! without case); the engine registers its own first, so an engine name wins. Of the engine's commands only those a
//! server with bots reaches are here (`exec`, `echo`, `kick`, `wait`); any other engine command name is reported as
//! not supported rather than run.
//!
//! **`exec`** (`Cmd_Exec_f`, `Cmd_ExecScript`, `cmd.c:1222-1325`): the CSJS engine reads a configuration file only from
//! the deployed game folder, never from the read-only data or archives (`XASH_DEDICATED` branch); here that is
//! [`crate::Resources::load_config`]. The file's text goes in front of the rest of the buffer, with a newline added
//! when it lacks one.

use csrs_game::{ClientId, EntityStore, Game};

use crate::cx::Cx;
use crate::msg::NetState;
use crate::Engine;

/// `MAX_CMD_BUFFER` (`cmd.c:21`).
pub const MAX_CMD_BUFFER: usize = 32768;
/// `MAX_CMD_LINE` (`cmd.c:22`).
pub const MAX_CMD_LINE: usize = 2048;

/// `cmd_text` and `cmd_wait`.
#[derive(Clone, Debug, Default)]
pub(crate) struct CmdBuf {
    data: Vec<u8>,
    wait: i32,
}

impl CmdBuf {
    /// `Cbuf_AddTextToBuffer` (`cmd.c:81-92`): `false` (nothing added) on overflow.
    pub(crate) fn add(&mut self, text: &[u8]) -> bool {
        if self.data.len() + text.len() >= MAX_CMD_BUFFER {
            return false;
        }
        self.data.extend_from_slice(text);
        true
    }

    /// `Cbuf_InsertTextToBuffer` (`cmd.c:135-147`): `text` in front, refused (`false`) when `requested` more bytes
    /// would overflow.
    pub(crate) fn insert(&mut self, text: &[u8], requested: usize) -> bool {
        if self.data.len() + requested >= MAX_CMD_BUFFER {
            return false;
        }
        self.data.splice(0..0, text.iter().copied());
        true
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// One pass of `Cbuf_ExecuteCommandsFromBuffer`'s loop (`cmd.c:167-243`): the next line, cut at a newline, a
    /// carriage return or a `;` outside quotes, without a `//` comment; `None` when the buffer is empty or a `wait`
    /// ends this run (which uses up one of its frames). An overlong line is dropped (`Err`) after its text left the
    /// buffer.
    pub(crate) fn next_line(&mut self) -> Option<Result<Vec<u8>, ()>> {
        if self.data.is_empty() {
            return None;
        }
        if self.wait > 0 {
            self.wait -= 1;
            return None;
        }
        let text = &self.data;
        let n = text.len();
        let at = |k: usize| text.get(k).copied().unwrap_or(0);
        let (mut quotes, mut comment) = (false, None::<usize>);
        let mut i = 0;
        while i < n {
            if comment.is_none() {
                if text[i] == b'"' {
                    quotes = !quotes;
                }
                if quotes {
                    if i < n - 1 && text[i] == b'\\' && (text[i + 1] == b'"' || text[i + 1] == b'\\') {
                        i += 1;
                    }
                } else {
                    if text[i] == b'/' && at(i + 1) == b'/' && (i == 0 || text[i - 1] <= b' ') {
                        comment = Some(i);
                    }
                    if text[i] == b';' {
                        break;
                    }
                }
            }
            if text[i] == b'\n' || text[i] == b'\r' {
                break;
            }
            i += 1;
        }
        let line = if i >= MAX_CMD_LINE - 1 { Err(()) } else { Ok(text[..comment.unwrap_or(i)].to_vec()) };
        if i >= n {
            self.data.clear();
        } else {
            self.data.drain(..=i);
        }
        Some(line)
    }
}

/// `SV_IsValidCmd` (`sv_game.c:1212-1220`): a server command must end in a newline or `;`.
pub fn is_valid_cmd(text: &str) -> bool {
    text.ends_with('\n') || text.ends_with(';')
}

/// `COM_DefaultExtension` for `exec`: `.cfg` added when the name has no extension after its last separator.
fn default_cfg(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    if base.contains('.') {
        name.to_owned()
    } else {
        format!("{name}.cfg")
    }
}

/// The engine commands Xash registers that this engine does not run (the dedicated server's set, `sv_cmds.c`,
/// `host.c`, `cmd.c`, `cvar.c`): named so that a line using one is reported as not supported rather than unknown.
const UNSUPPORTED: &[&str] = &[
    "map", "changelevel", "restart", "reload", "status", "quit", "exit", "killserver", "say", "setpause", "pause",
    "unpause", "autosave", "save", "load", "addip", "removeip", "listip", "writeip", "banid", "removeid", "listid",
    "writeid", "serverinfo", "fullserverinfo", "localinfo", "edicts", "entpatch", "maps", "alias", "set", "seta",
    "toggle", "cvarlist", "cmdlist", "stuffcmds", "userconfigd", "kill",
];

impl<S: EntityStore> Engine<S> {
    /// `pfnServerCommand`: `text` appended to the command buffer after `SV_IsValidCmd`.
    pub(crate) fn server_command_text(&mut self, text: &str) {
        if !is_valid_cmd(text) {
            self.messages.push(format!("bad server command {text}"));
        } else if !self.cbuf.add(text.as_bytes()) {
            self.messages.push("Cbuf_AddTextToBuffer: overflow".into());
        }
    }

    /// The configuration files a map spawn or a deactivation queues (`sv_init.c:683-689`, `:956-962`): the file the
    /// cvar `named` names, if any, then `map_file`.
    pub(crate) fn queue_map_configs(&mut self, map_file: &str, named: &str) {
        let cycle = self.cvars.string(named);
        if !cycle.is_empty() {
            self.server_command_text(&format!("exec {cycle}\n"));
        }
        self.server_command_text(&format!("exec {map_file}\n"));
    }

    /// A console line from the host (`Host_GetCommands`): added to the buffer (a newline appended when it lacks
    /// one, as the console reader keeps the line's own), then the buffer run. The game's commands are reached
    /// through [`Game::server_command`].
    pub fn console_command<G>(&mut self, game: &mut G, line: &str)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let mut text = line.to_owned();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        if !self.cbuf.add(text.as_bytes()) {
            self.messages.push("Cbuf_AddTextToBuffer: overflow".into());
            return;
        }
        self.cbuf_execute(game);
    }

    /// `Cbuf_Execute`: each line of the buffer, until it is empty or a `wait`.
    pub(crate) fn cbuf_execute<G>(&mut self, game: &mut G)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        while let Some(line) = self.cbuf.next_line() {
            match line {
                Ok(l) => self.execute_line(game, &String::from_utf8_lossy(&l)),
                Err(()) => self.messages.push("Cbuf_ExecuteCommandsFromBuffer: command string owerflow".into()),
            }
        }
    }

    /// `Cmd_ExecuteString` for one line.
    fn execute_line<G>(&mut self, game: &mut G, line: &str)
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let (argv, _) = csrs_signon::cmd::tokenize_with_args(line.as_bytes());
        let argv: Vec<String> = argv.iter().map(|t| String::from_utf8_lossy(t).into_owned()).collect();
        let Some(name) = argv.first() else { return };
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "exec" => return self.cmd_exec(&argv),
            "echo" => {
                // `Cmd_Echo_f`: the arguments joined by spaces.
                self.messages.push(argv[1..].join(" "));
                return;
            }
            "wait" => {
                // `Cmd_Wait_f` (`cmd.c:363-372`).
                self.cbuf.wait = argv.get(1).map_or(1, |a| csrs_text::num::atoi(a.as_bytes()).max(1));
                return;
            }
            "kick" => return self.cmd_kick(game, &argv),
            _ => {}
        }
        if UNSUPPORTED.contains(&lower.as_str()) {
            self.messages.push(format!("console: the engine command \"{name}\" is not supported by this server; ignored"));
            return;
        }
        let owned = line.to_owned();
        if self.event(game, "dll.server_command", None, |g, cx| g.server_command(cx, &owned)) {
            self.deliver_freed(game);
            return;
        }
        // `Cvar_CommandWithPrivilegeCheck` (`cvar.c:979-1016`): print with one token, set with two.
        let found = self.cvars.vars().iter().find(|v| v.name.eq_ignore_ascii_case(name)).map(|v| (v.name.clone(), v.string.clone(), v.flags));
        if let Some((real, string, flags)) = found {
            if argv.len() == 1 {
                self.messages.push(format!("\"{real}\" is \"{string}\""));
            } else if flags & crate::cvar::FCVAR_SPONLY != 0 && self.settings.max_clients > 1 {
                self.messages.push(format!("can't set \"{real}\" in multiplayer"));
            } else {
                self.set_cvar(&real, &argv[1]);
            }
            return;
        }
        self.messages.push(format!("Unknown command \"{name}\""));
    }

    /// `Cmd_Exec_f` for one file (no wildcards: none of the game's `exec` lines has one).
    fn cmd_exec(&mut self, argv: &[String]) {
        if argv.len() != 2 {
            self.messages.push("Usage: exec <PATTERN>".into());
            return;
        }
        let path = default_cfg(&argv[1]);
        if path.contains(['*', '?']) {
            self.messages.push(format!("console: exec with a wildcard ({path}) is not supported by this server; ignored"));
            return;
        }
        // "don't execute game.cfg in singleplayer".
        if self.settings.max_clients == 1 && path.eq_ignore_ascii_case("game.cfg") {
            return;
        }
        self.messages.push(format!("execing {}", argv[1]));
        // A nasty name is refused without a word (`cmd.c:1228-1231`).
        if crate::resources::nasty_path(&path) {
            return;
        }
        let Some(f) = self.resources.load_config(&path) else {
            self.messages.push(format!("couldn't exec {path}"));
            return;
        };
        let ok = if !f.is_empty() && f.last() != Some(&b'\n') {
            // Inserted as C does: the text (refused if it and its newline would overflow), then the newline in front.
            self.cbuf.insert(&f, f.len() + 1) && self.cbuf.insert(b"\n", 1)
        } else {
            self.cbuf.insert(&f, f.len())
        };
        if !ok {
            self.messages.push("Cbuf_InsertTextToBuffer: overflow".into());
        }
    }

    /// `SV_Kick_f` (`sv_cmds.c:571-594`) and `SV_KickPlayer` (`sv_client.c:594-630`): `#userid` or an exact name.
    /// A fake client is dropped at once (`SV_DropClient`). A network client's drop belongs to the transport layer:
    /// it is queued for [`crate::net::NetServer`], which drops it at its next frame (a deviation in timing from C,
    /// which drops it inside the command).
    fn cmd_kick<G>(&mut self, game: &mut G, argv: &[String])
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let Some(param) = argv.get(1) else {
            self.messages.push("Usage: kick <#id|name> [reason]".into());
            return;
        };
        let max = usize::from(self.settings.max_clients).min(self.clients.len());
        let taken = |cl: &crate::Client| cl.active || cl.net.state != NetState::Free;
        let by_id = param.strip_prefix('#').filter(|d| d.bytes().next().is_some_and(|b| b.is_ascii_digit()));
        let found = match by_id {
            Some(d) => {
                let id = csrs_text::num::atoi(d.as_bytes());
                (0..max).find(|&ci| taken(&self.clients[ci]) && self.clients[ci].net.userid == id)
            }
            None => (!param.is_empty()).then(|| (0..max).find(|&ci| taken(&self.clients[ci]) && self.clients[ci].name == *param)).flatten(),
        };
        let Some(ci) = found else {
            self.messages.push("Client is not on the server".into());
            return;
        };
        let reason = argv.get(2).cloned().unwrap_or_default();
        let name = self.clients[ci].name.clone();
        let text = if reason.is_empty() { format!("{name} was kicked\n") } else { format!("{name} was kicked with message: \"{reason}\"\n") };
        self.broadcast_print(Some(ci), &text);
        self.messages.push(text.trim_end().to_owned());
        let c = ClientId(ci as u8);
        if self.clients[ci].fake {
            self.drop_fake(game, c);
        } else {
            let msg = if reason.is_empty() { "You were kicked from the game\n".to_owned() } else { format!("You were kicked from the game with message: \"{reason}\"\n") };
            self.client_print(ci, &msg);
            self.pending_kicks.push(c);
        }
    }

    /// `SV_BroadcastPrintf` (`sv_cmds.c:49-81`): an `svc_print` in the reliable stream of every spawned network
    /// client but `ignore`.
    pub(crate) fn broadcast_print(&mut self, ignore: Option<usize>, text: &str) {
        let Some(t) = self.tables.as_ref() else { return };
        for (ci, cl) in self.clients.iter_mut().enumerate() {
            if cl.fake || Some(ci) == ignore || cl.net.state != NetState::Spawned {
                continue;
            }
            csrs_msg::svc::write(&mut cl.net.reliable, t, &csrs_msg::svc::Svc::Print(csrs_msg::Text::new(text.as_bytes())));
        }
    }

    /// `SV_ClientPrintf`: an `svc_print` in one network client's reliable stream (a fake client gets nothing).
    pub(crate) fn client_print(&mut self, ci: usize, text: &str) {
        let Some(t) = self.tables.as_ref() else { return };
        let Some(cl) = self.clients.get_mut(ci) else { return };
        if cl.fake {
            return;
        }
        csrs_msg::svc::write(&mut cl.net.reliable, t, &csrs_msg::svc::Svc::Print(csrs_msg::Text::new(text.as_bytes())));
    }

    /// The network clients a `kick` asked to drop since the last call (the transport layer drops them).
    pub fn take_pending_kicks(&mut self) -> Vec<ClientId> {
        std::mem::take(&mut self.pending_kicks)
    }

    /// Whether the command buffer holds text that has not run.
    pub fn commands_pending(&self) -> bool {
        !self.cbuf.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        let mut b = CmdBuf::default();
        assert!(b.add(text.as_bytes()));
        let mut out = Vec::new();
        while let Some(l) = b.next_line() {
            out.push(String::from_utf8(l.unwrap()).unwrap());
        }
        out
    }

    #[test]
    fn lines_split_at_newlines_and_semicolons_outside_quotes() {
        assert_eq!(lines("bot_enable 1\nbot_quota 0;echo \"a;b\"\r\n"), ["bot_enable 1", "bot_quota 0", "echo \"a;b\"", ""]);
    }

    #[test]
    fn comments_end_a_line_only_after_whitespace() {
        assert_eq!(lines("bot_enable 1 // allow bots\nsv_downloadurl http://x/y\n"), ["bot_enable 1 ", "sv_downloadurl http://x/y"]);
        assert_eq!(lines("// whole line\nnext\n"), ["", "next"]);
    }

    #[test]
    fn escaped_quotes_stay_inside_a_quoted_string() {
        assert_eq!(lines("say \"x\\\";y\";z\n"), ["say \"x\\\";y\"", "z"]);
    }

    #[test]
    fn wait_stops_the_run_for_one_pass() {
        let mut b = CmdBuf::default();
        assert!(b.add(b"a\nb\n"));
        assert_eq!(b.next_line(), Some(Ok(b"a".to_vec())));
        b.wait = 1;
        assert_eq!(b.next_line(), None);
        assert_eq!(b.next_line(), Some(Ok(b"b".to_vec())));
    }

    #[test]
    fn inserted_text_runs_first_and_overflow_is_refused() {
        let mut b = CmdBuf::default();
        assert!(b.add(b"after\n"));
        assert!(b.insert(b"first\n", 6));
        assert_eq!(b.next_line(), Some(Ok(b"first".to_vec())));
        assert!(!b.add(&vec![b'x'; MAX_CMD_BUFFER]));
        assert!(!b.insert(b"y", MAX_CMD_BUFFER));
    }

    #[test]
    fn server_commands_must_end_a_line() {
        assert!(is_valid_cmd("kick \"Bot\"\n"));
        assert!(is_valid_cmd("exec game.cfg;"));
        assert!(!is_valid_cmd("kick x"));
        assert!(!is_valid_cmd(""));
    }

    #[test]
    fn exec_adds_cfg_only_without_an_extension() {
        assert_eq!(default_cfg("game_init"), "game_init.cfg");
        assert_eq!(default_cfg("game_init.cfg"), "game_init.cfg");
        assert_eq!(default_cfg("dir.d/name"), "dir.d/name.cfg");
    }
}
