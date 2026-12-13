// SPDX-License-Identifier: GPL-3.0-or-later
//! Text commands as the engine splits and tokenizes them. The sign-on is driven by text: the
//! connectionless commands and the client's `clc_stringcmd`s are tokenized the same way, and the
//! server's `svc_stufftext` goes through the client's command buffer first.

/// `MAX_CMD_TOKENS` (`engine/common/common.h:114`): tokens past this are dropped.
pub const MAX_CMD_TOKENS: usize = 80;
/// The token buffer of `Cmd_TokenizeString` (`MAX_CMD_BUFFER`, `cmd.c:21`): a longer token is cut.
pub const MAX_TOKEN: usize = 32768 - 1;

/// `Cmd_TokenizeString` (`engine/common/cmd.c:574-625`): the tokens of the first line of `text`. Between
/// tokens it skips white space up to a newline, which ends the command; each token is read by
/// `COM_ParseFileSafe` with `PFILE_IGNOREBRACKET` ([`csrs_text::parse`]):
/// - `//` starts a comment to the end of the line;
/// - `"` starts a quoted token, in which `\"` is a quote; an unclosed quote runs to the end;
/// - `{`, `}`, `,` and `'` are tokens of their own (brackets are part of words).
pub fn tokenize(text: &[u8]) -> Vec<Vec<u8>> {
    tokenize_with_args(text).0
}

/// [`tokenize`], and where `cmd_args` points: `Cmd_TokenizeString` sets it to `""` at the first token and to the
/// text at the start of the second (`cmd.c:607-608`), so it is the rest of the text from there, newlines and later
/// lines included. `None`: no second token (`""` after one token; C's `NULL` after none).
pub fn tokenize_with_args(text: &[u8]) -> (Vec<Vec<u8>>, Option<usize>) {
    use csrs_text::parse::{parse_file, Flags};
    let mut out = Vec::new();
    let mut args = None;
    let mut seen = 0usize;
    let mut i = 0;
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    loop {
        while at(i) != 0 && at(i) <= b' ' && at(i) != b'\r' && at(i) != b'\n' {
            i += 1;
        }
        if at(i) == b'\n' || at(i) == b'\r' || at(i) == 0 {
            return (out, args);
        }
        // C switches on `cmd_argc`, which stops growing at `MAX_CMD_TOKENS`; only its values 0 and 1 matter here.
        if seen == 1 {
            args = Some(i);
        }
        let p = parse_file(text, i, MAX_TOKEN + 1, Flags::NO_BRACKETS_AS_TOKEN);
        let Some(next) = p.next else { return (out, args) };
        i = next;
        seen += 1;
        if out.len() < MAX_CMD_TOKENS {
            out.push(p.token.text);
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
    #[test]
    fn args_start_at_the_second_token() {
        let t = b"menuselect  \"1 2\" x\nnext";
        let (argv, args) = super::tokenize_with_args(t);
        assert_eq!(argv, [b"menuselect".to_vec(), b"1 2".to_vec(), b"x".to_vec()]);
        assert_eq!(&t[args.unwrap()..], b"\"1 2\" x\nnext");
        assert_eq!(super::tokenize_with_args(b"joinclass"), (vec![b"joinclass".to_vec()], None));
        assert_eq!(super::tokenize_with_args(b"  \n"), (vec![], None));
    }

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
