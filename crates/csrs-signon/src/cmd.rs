// SPDX-License-Identifier: GPL-3.0-or-later
//! Text commands as the engine splits and tokenizes them. The sign-on is driven by text: the
//! connectionless commands and the client's `clc_stringcmd`s are tokenized the same way, and the
//! server's `svc_stufftext` goes through the client's command buffer first.

/// `MAX_CMD_TOKENS` (`engine/common/common.h:114`): tokens past this are dropped.
pub const MAX_CMD_TOKENS: usize = 80;
/// The token buffer of `Cmd_TokenizeString` (`MAX_CMD_BUFFER`, `cmd.c:21`): a longer token is cut.
pub const MAX_TOKEN: usize = 32768 - 1;

fn single(c: u8) -> bool {
    // `COM_IsSingleChar` with `PFILE_IGNOREBRACKET` (`public/crtlib.c:713-731`): brackets are
    // part of words, but braces, commas and single quotes are tokens of their own.
    matches!(c, b'{' | b'}' | b',' | b'\'')
}

/// `Cmd_TokenizeString` (`engine/common/cmd.c:574-625`) with `COM_ParseFileSafe`
/// (`public/crtlib.c:743-870`): the tokens of the first line of `text`.
/// - Whitespace is any byte up to `' '`; a newline ends the command.
/// - `//` starts a comment to the end of the line.
/// - `"` starts a quoted token, in which `\"` is a quote; an unclosed quote runs to the end.
/// - `{`, `}`, `,` and `'` are tokens of their own.
pub fn tokenize(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    loop {
        while at(i) != 0 && at(i) <= b' ' && at(i) != b'\r' && at(i) != b'\n' {
            i += 1;
        }
        if at(i) == b'\n' || at(i) == b'\r' || at(i) == 0 {
            return out;
        }
        // COM_ParseFileSafe: whitespace (newlines included) and comments first.
        loop {
            while at(i) != 0 && at(i) <= b' ' {
                i += 1;
            }
            if at(i) == b'/' && at(i + 1) == b'/' {
                while at(i) != 0 && at(i) != b'\n' {
                    i += 1;
                }
                continue;
            }
            break;
        }
        if at(i) == 0 {
            return out;
        }
        let mut tok = Vec::new();
        let push = |tok: &mut Vec<u8>, c: u8| {
            if tok.len() < MAX_TOKEN {
                tok.push(c);
            }
        };
        let c = at(i);
        if c == b'"' {
            i += 1;
            loop {
                let c = at(i);
                if c == 0 {
                    break;
                }
                i += 1;
                if c == b'\\' && at(i) == b'"' {
                    push(&mut tok, b'"');
                    i += 1;
                    continue;
                }
                if c == b'"' {
                    break;
                }
                push(&mut tok, c);
            }
        } else if single(c) {
            tok.push(c);
            i += 1;
        } else {
            loop {
                push(&mut tok, at(i));
                i += 1;
                if single(at(i)) || at(i) <= 32 {
                    break;
                }
            }
        }
        if out.len() < MAX_CMD_TOKENS {
            out.push(tok);
        }
    }
}

/// How the client's command buffer cuts text into command lines (`Cbuf_ExecuteCommandsFromBuffer`,
/// `cmd.c:167-244`): at `\n` or `\r` always, at `;` outside quotes and comments. A `//` at the start
/// or after whitespace, outside quotes, drops the rest of the line. Empty lines are kept out.
pub fn lines(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut quotes = false;
        let mut comment = None;
        let mut i = 0;
        while i < rest.len() {
            if comment.is_none() {
                if rest[i] == b'"' {
                    quotes = !quotes;
                }
                if quotes {
                    if i + 1 < rest.len() && rest[i] == b'\\' && (rest[i + 1] == b'"' || rest[i + 1] == b'\\') {
                        i += 1;
                    }
                } else {
                    if rest[i] == b'/' && rest.get(i + 1) == Some(&b'/') && (i == 0 || rest[i - 1] <= b' ') {
                        comment = Some(i);
                    }
                    if rest[i] == b';' {
                        break;
                    }
                }
            }
            if rest[i] == b'\n' || rest[i] == b'\r' {
                break;
            }
            i += 1;
        }
        let line = &rest[..comment.unwrap_or(i).min(rest.len())];
        if !line.is_empty() {
            out.push(line.to_vec());
        }
        rest = if i >= rest.len() { &[] } else { &rest[i + 1..] };
    }
    out
}

/// The first token of a command line, as the dispatchers compare it (case-sensitive `Q_strcmp`).
pub fn name(line: &[u8]) -> Vec<u8> {
    tokenize(line).into_iter().next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Vec<String> {
        tokenize(s.as_bytes()).into_iter().map(|v| String::from_utf8(v).unwrap()).collect()
    }

    #[test]
    fn tokens() {
        assert_eq!(t("connect 49 -5 \"\\a\\b\" \"\\name\\x\"\n"), ["connect", "49", "-5", "\\a\\b", "\\name\\x"]);
        assert_eq!(t("spawn 1"), ["spawn", "1"]);
        assert_eq!(t("  say a,b // c"), ["say", "a", ",", "b"]);
        assert_eq!(t("x \"a\\\"b\" y"), ["x", "a\"b", "y"]);
        assert_eq!(t("x \"open"), ["x", "open"]);
        assert_eq!(t("first\nsecond"), ["first"]);
        // Kept engine behaviour: a comment after the first token is skipped by COM_ParseFileSafe,
        // which then skips the newline too and goes on tokenizing the next line.
        assert_eq!(t("say a // c\nquit"), ["say", "a", "quit"]);
        assert_eq!(t("(a) 'b"), ["(a)", "'", "b"]);
        assert!(t("").is_empty());
    }

    #[test]
    fn command_lines() {
        let l = |s: &str| lines(s.as_bytes()).into_iter().map(|v| String::from_utf8(v).unwrap()).collect::<Vec<_>>();
        assert_eq!(l("reconnect\n"), ["reconnect"]);
        assert_eq!(l("a;b\nc"), ["a", "b", "c"]);
        assert_eq!(l("say \"x;y\";z"), ["say \"x;y\"", "z"]);
        assert_eq!(l("a // b;c\nd"), ["a ", "d"]);
        assert_eq!(l("say \"x\nreconnect\""), ["say \"x", "reconnect\""]);
    }
}
