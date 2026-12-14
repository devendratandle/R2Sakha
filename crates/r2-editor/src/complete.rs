//! Code suggestions while typing: what the word under the caret could become.
//!
//! The app gathers the names (the session's variables, a data frame's
//! columns); everything that can be decided from the text alone is here:
//! which word is being typed and whether it follows `df$`, which names match
//! it and in what order, and the list's own selection. Inside a string or a
//! comment nothing is suggested.

use crate::highlight::{highlight_line, Kind, LineState, CONSTANTS, KEYWORDS};

/// Most suggestions shown at once in the list.
pub const MAX_ITEMS: usize = 50;

/// A name R2 accepts goes on with these.
fn is_name_char(c: char) -> bool { c.is_alphanumeric() || c == '.' || c == '_' }

/// What is being typed at the caret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// Column where the word being typed starts (the caret is its end).
    pub start: usize,
    /// The word so far; may be empty right after `$`.
    pub prefix: String,
    /// `Some(df)` after `df$`: the word is one of `df`'s columns.
    pub column_of: Option<String>,
}

/// The word being typed at column `col` of `line`, unless the caret is in a
/// string or a comment. `state` is the line's start state (an open string
/// carried from the line above).
pub fn context(line: &str, col: usize, state: LineState) -> Option<Context> {
    let chars: Vec<char> = line.chars().collect();
    let col = col.min(chars.len());
    if col > 0 {
        let (spans, _) = highlight_line(line, state);
        // the character before the caret is in a string or comment, and is
        // not the quote that closes a string
        let quoted = spans.iter().any(|s| matches!(s.kind, Kind::Str | Kind::Comment) && s.start < col && col <= s.end
                                          && !(s.kind == Kind::Str && col == s.end && closes(&chars, s.start, s.end)));
        if quoted { return None; }
    } else if state.open_quote.is_some() {
        return None;
    }
    let mut start = col;
    while start > 0 && is_name_char(chars[start - 1]) { start -= 1; }
    let prefix: String = chars[start..col].iter().collect();
    // a number is not a name
    if prefix.starts_with(|c: char| c.is_ascii_digit()) { return None; }
    let column_of = if start > 0 && chars[start - 1] == '$' {
        let end = start - 1;
        let mut s = end;
        while s > 0 && is_name_char(chars[s - 1]) { s -= 1; }
        let df: String = chars[s..end].iter().collect();
        if df.is_empty() || df.starts_with(|c: char| c.is_ascii_digit()) { return None; }
        Some(df)
    } else { None };
    Some(Context { start, prefix, column_of })
}

/// The span `start..end` is a string that closes at `end - 1`.
fn closes(chars: &[char], start: usize, end: usize) -> bool {
    let q = chars[start];
    end >= start + 2 && matches!(q, '"' | '\'') && chars.get(end - 1) == Some(&q)
}

/// One suggestion: the name, and what it is ("variable", "column", …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub text: String,
    pub kind: &'static str,
}

/// R's keywords and constants (`function`, `TRUE`, `NULL`, …).
pub fn keywords() -> impl Iterator<Item = &'static str> { KEYWORDS.iter().chain(CONSTANTS.iter()).copied() }

/// The names written in a script, outside strings and comments, for
/// suggesting a name already used. Short names are left out: they are
/// quicker typed than chosen.
pub fn words_in(lines: &[String]) -> Vec<String> {
    let mut state = LineState::default();
    let mut out: Vec<String> = vec![];
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        let (spans, next) = highlight_line(line, state);
        state = next;
        let skip = |i: usize| spans.iter().any(|s| matches!(s.kind, Kind::Str | Kind::Comment | Kind::Number) && s.start <= i && i < s.end);
        let mut i = 0;
        while i < chars.len() {
            if is_name_char(chars[i]) && !skip(i) && (i == 0 || !is_name_char(chars[i - 1])) {
                let s = i;
                while i < chars.len() && is_name_char(chars[i]) { i += 1; }
                let w: String = chars[s..i].iter().collect();
                if w.chars().count() >= 3 && !w.starts_with(|c: char| c.is_ascii_digit()) && !out.contains(&w) { out.push(w); }
            } else { i += 1; }
        }
    }
    out
}

/// The names that match `prefix`, best first: those starting with it as
/// typed, then those starting with it in another case, then those holding it
/// elsewhere; within each, in the order given (a data frame's columns stay
/// in the data's order). A name given twice keeps its first kind, so list
/// the most telling source first. The word exactly as typed is left out:
/// there is nothing to finish.
pub fn matches<'a>(prefix: &str, names: impl IntoIterator<Item = (&'a str, &'static str)>) -> Vec<Item> {
    let low = prefix.to_lowercase();
    let mut found: Vec<(u8, Item)> = vec![];
    for (name, kind) in names {
        if name == prefix || found.iter().any(|(_, i)| i.text == name) { continue; }
        let rank = if name.starts_with(prefix) { 0 }
                   else if name.to_lowercase().starts_with(&low) { 1 }
                   else if prefix.chars().count() >= 2 && name.to_lowercase().contains(&low) { 2 }
                   else { continue };
        found.push((rank, Item { text: name.to_string(), kind }));
    }
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().take(MAX_ITEMS).map(|(_, i)| i).collect()
}

/// The call the caret is inside: `t.test(x, |` is in `t.test`, at its
/// second argument (`arg` counts from 0).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub name: String,
    pub arg: usize,
}

/// The innermost call open at the end of `text` (the code before the caret,
/// which may span lines; `state` is its first line's start state). Brackets
/// and commas in strings and comments do not count, nor do `if (`, `for (`,
/// `while (`, `function (` and a bare `(`.
pub fn call_at(text: &str, state: LineState) -> Option<Call> {
    // (name, commas so far) for each open bracket; `[` and `{` hold None
    let mut open: Vec<Option<(String, usize)>> = vec![];
    let mut state = state;
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let (spans, next) = highlight_line(line, state);
        state = next;
        let quiet = |i: usize| spans.iter().any(|s| matches!(s.kind, Kind::Str | Kind::Comment) && s.start <= i && i < s.end);
        for (i, &ch) in chars.iter().enumerate() {
            if quiet(i) { continue; }
            match ch {
                '(' => {
                    let mut e = i;
                    while e > 0 && chars[e - 1] == ' ' { e -= 1; }
                    let mut s = e;
                    while s > 0 && is_name_char(chars[s - 1]) { s -= 1; }
                    let name: String = chars[s..e].iter().collect();
                    let real = !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())
                               && !["if", "for", "while", "function", "return"].contains(&name.as_str());
                    open.push(real.then_some((name, 0)));
                }
                '[' | '{' => open.push(None),
                ')' | ']' | '}' => { open.pop(); }
                ',' => if let Some(Some((_, n))) = open.last_mut() { *n += 1; },
                _ => {}
            }
        }
    }
    match open.pop() {
        Some(Some((name, arg))) => Some(Call { name, arg }),
        _ => None,
    }
}

/// A function's arguments as `args()` prints it, `function(x, y = NULL)`,
/// and the first comment line of its body as what it does, if there is one.
pub fn parse_args(text: &str) -> Option<(Vec<String>, String)> {
    let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let after = text.strip_prefix("function")?.trim_start().strip_prefix('(')?;
    let chars: Vec<char> = after.chars().collect();
    // inside the argument list: brackets nested in a default, and strings
    let (mut depth, mut quote, mut cur, mut args) = (0usize, None::<char>, String::new(), vec![]);
    let mut end = None;
    for (j, &ch) in chars.iter().enumerate() {
        if let Some(q) = quote {
            if ch == q && (j == 0 || chars[j - 1] != '\\') { quote = None; }
        } else {
            match ch {
                ')' if depth == 0 => { end = Some(j); break; }
                ',' if depth == 0 => { args.push(tidy(&cur)); cur.clear(); continue; }
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                '"' | '\'' => quote = Some(ch),
                _ => {}
            }
        }
        cur.push(ch);
    }
    let end = end?;
    let last = tidy(&cur);
    if !last.is_empty() || !args.is_empty() { args.push(last); }
    let about = chars[end..].iter().collect::<String>().lines()
        .map(str::trim).find(|l| l.starts_with('#'))
        .map(|l| l.trim_start_matches('#').trim().to_string()).unwrap_or_default();
    Some((args, about))
}

/// Which of `args` is being typed at the end of `before`, in `call`: by name
/// once `name =` is written, else by place; past the last, `...` if taken.
pub fn arg_at(before: &str, call: &Call, args: &[String]) -> Option<usize> {
    let piece = before.rsplit([',', '(']).next().unwrap_or("");
    let named = piece.split_once('=')
        .filter(|(n, rest)| !rest.starts_with('=') && !n.ends_with(['!', '<', '>']))
        .and_then(|(n, _)| args.iter().position(|a| arg_name(a) == n.trim()));
    named.or(if call.arg < args.len() { Some(call.arg) } else { args.iter().position(|a| a == "...") })
}

/// An argument's name: `na.rm` of `na.rm = FALSE`.
pub fn arg_name(arg: &str) -> &str { arg.split('=').next().unwrap_or(arg).trim() }

/// The open list: where its word is, what it offers, which one is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popup {
    pub line: usize,
    pub ctx: Context,
    pub items: Vec<Item>,
    pub sel: usize,
    /// First item shown, when the list is longer than its box.
    pub top: usize,
}

impl Popup {
    /// Move the choice by `d`, wrapping at the ends, keeping it in the
    /// `rows` shown.
    pub fn step(&mut self, d: isize, rows: usize) {
        let n = self.items.len() as isize;
        if n == 0 { return; }
        self.sel = (self.sel as isize + d).rem_euclid(n) as usize;
        let rows = rows.max(1);
        if self.sel < self.top { self.top = self.sel; }
        if self.sel >= self.top + rows { self.top = self.sel + 1 - rows; }
    }

    pub fn chosen(&self) -> Option<&Item> { self.items.get(self.sel) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(line: &str) -> Option<Context> { context(line, line.chars().count(), LineState::default()) }

    #[test]
    fn the_word_at_the_caret() {
        assert_eq!(ctx("x <- mea"), Some(Context { start: 5, prefix: "mea".into(), column_of: None }));
        assert_eq!(ctx("summary(my.da"), Some(Context { start: 8, prefix: "my.da".into(), column_of: None }));
        assert_eq!(ctx("").map(|c| c.prefix), Some(String::new()));
        // in the middle of a line, the word up to the caret
        assert_eq!(context("mean(x)", 3, LineState::default()).map(|c| c.prefix), Some("mea".into()));
    }

    #[test]
    fn after_a_dollar_the_columns_of_that_frame() {
        assert_eq!(ctx("mean(iris$Sep"), Some(Context { start: 10, prefix: "Sep".into(), column_of: Some("iris".into()) }));
        assert_eq!(ctx("my_data.2$").map(|c| c.column_of), Some(Some("my_data.2".into())));
        assert_eq!(ctx("x$").map(|c| c.prefix), Some(String::new()));
        // `$` with nothing named before it
        assert_eq!(ctx("($a"), None);
    }

    #[test]
    fn nothing_in_strings_comments_or_numbers() {
        assert_eq!(ctx("read.csv(\"da"), None);
        assert_eq!(ctx("x <- 1 # mea"), None);
        assert_eq!(ctx("x <- 12"), None);
        assert_eq!(context("abc", 2, LineState { open_quote: Some('"') }), None);
        // after a closed string, a name again
        assert_eq!(ctx("paste(\"a\", su").map(|c| c.prefix), Some("su".into()));
        assert_eq!(ctx("'it' ").map(|c| c.prefix), Some(String::new()));
    }

    #[test]
    fn matches_are_ordered_best_first() {
        let names = [("mean", "function"), ("Mean_score", "variable"), ("my_mean", "variable"), ("median", "function"), ("me", "variable")];
        let got: Vec<String> = matches("me", names).into_iter().map(|i| i.text).collect();
        // as typed; then another case; then inside; each in the order given; "me" itself left out
        assert_eq!(got, ["mean", "median", "Mean_score", "my_mean"]);
        let cols = [("Sepal.Length", "column"), ("Sepal.Width", "column")];
        assert_eq!(matches("Sep", cols).into_iter().map(|i| i.text).collect::<Vec<_>>(), ["Sepal.Length", "Sepal.Width"]);
        // one letter: only beginnings
        let got: Vec<String> = matches("m", [("mean", "f"), ("sum", "f")]).into_iter().map(|i| i.text).collect();
        assert_eq!(got, ["mean"]);
        // the first kind given wins
        assert_eq!(matches("da", [("data", "variable"), ("data", "in script")])[0].kind, "variable");
        // nothing typed: everything
        assert_eq!(matches("", [("Species", "column"), ("Petal.Width", "column")]).len(), 2);
    }

    #[test]
    fn words_already_in_the_script() {
        let lines: Vec<String> = ["scores <- read.csv(\"scores_file.csv\")", "fit <- lm(y ~ x, scores) # model here", "z <- 1e10"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(words_in(&lines), ["scores", "read.csv", "fit"]);
    }

    #[test]
    fn the_call_and_argument_at_the_caret() {
        let at = |t: &str| call_at(t, LineState::default());
        assert_eq!(at("t.test(x, "), Some(Call { name: "t.test".into(), arg: 1 }));
        assert_eq!(at("y <- mean("), Some(Call { name: "mean".into(), arg: 0 }));
        // the innermost open call; a closed one is passed
        assert_eq!(at("summary(lm(y ~ x, data = d), "), Some(Call { name: "summary".into(), arg: 1 }));
        assert_eq!(at("mean(c(1, 2, "), Some(Call { name: "c".into(), arg: 2 }));
        // commas inside [ ] and strings do not count
        assert_eq!(at("mean(d[1, 2], \"a,b\", "), Some(Call { name: "mean".into(), arg: 2 }));
        // over lines
        assert_eq!(at("t.test(x,\n       y,\n       "), Some(Call { name: "t.test".into(), arg: 2 }));
        // not calls
        assert_eq!(at("if (x > "), None);
        assert_eq!(at("f <- function(a, "), None);
        assert_eq!(at("(1 + "), None);
        assert_eq!(at("mean(x)"), None);
        assert_eq!(at("# mean("), None);
        assert_eq!(at("x <- \"mean("), None);
    }

    #[test]
    fn arguments_from_what_args_prints() {
        let t = "function(x, y = NULL, mu = 0, alternative = \"two.sided\",\n    conf.level = 0.95, paired = FALSE)\n{\n    # Student's t-test (one-sample, two-sample, paired)\n    # Returns: statistic\n    .Built-in\n}";
        let (args, about) = parse_args(t).unwrap();
        assert_eq!(args, ["x", "y = NULL", "mu = 0", "alternative = \"two.sided\"", "conf.level = 0.95", "paired = FALSE"]);
        assert_eq!(about, "Student's t-test (one-sample, two-sample, paired)");
        assert_eq!(arg_name(&args[3]), "alternative");
        let (args, about) = parse_args("function(a, b = <default>, ...)\n{\n    <user-defined>\n}").unwrap();
        assert_eq!(args, ["a", "b = <default>", "..."]);
        assert_eq!(about, "");
        assert_eq!(parse_args("function() NULL").unwrap().0, Vec::<String>::new());
        assert_eq!(parse_args("function(sep = \",\", f = c(1, 2))").unwrap().0, ["sep = \",\"", "f = c(1, 2)"]);
        assert!(parse_args("3.14").is_none());
    }

    #[test]
    fn the_argument_being_typed() {
        let args: Vec<String> = ["x", "y = NULL", "paired = FALSE", "..."].iter().map(|s| s.to_string()).collect();
        let at = |before: &str| arg_at(before, &call_at(before, LineState::default()).unwrap(), &args);
        assert_eq!(at("t.test(a, "), Some(1));
        assert_eq!(at("t.test(a, paired = "), Some(2));
        assert_eq!(at("t.test(paired = TRUE, "), Some(1));
        // a comparison is not a name
        assert_eq!(at("t.test(a == 1, "), Some(1));
        assert_eq!(at("t.test(a, b, c, d, "), Some(3));
        let two: Vec<String> = vec!["x".into(), "y".into()];
        assert_eq!(arg_at("f(1, 2, ", &call_at("f(1, 2, ", LineState::default()).unwrap(), &two), None);
    }

    #[test]
    fn the_choice_wraps_and_stays_in_view() {
        let items = (0..10).map(|i| Item { text: format!("n{i}"), kind: "variable" }).collect();
        let mut p = Popup { line: 0, ctx: ctx("n").unwrap(), items, sel: 0, top: 0 };
        p.step(-1, 4);
        assert_eq!((p.sel, p.top), (9, 6));
        p.step(1, 4);
        assert_eq!((p.sel, p.top), (0, 0));
        p.step(5, 4);
        assert_eq!((p.sel, p.top), (5, 2));
        assert_eq!(p.chosen().map(|i| i.text.as_str()), Some("n5"));
    }
}
