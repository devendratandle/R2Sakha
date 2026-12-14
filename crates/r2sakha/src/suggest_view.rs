//! Code suggestions while typing, in a script and at the Console prompt.
//!
//! What matches what is decided in `r2_editor::complete` (tested headless).
//! Here: the keys and clicks that work the list, gathering the names (the
//! session's variables, a data frame's columns asked of R2, R's keywords,
//! names already written), and painting the box under the word.

use r2_editor::complete::{self, Call, Context, Popup};
use r2_editor::highlight::LineState;
use r2_ui::{Frame, InputEvent, KeyCode, MouseButton, Rect, Renderer, Theme};

use crate::session::Req;
use crate::ui::{inside, mix};
use crate::Gui;

/// Suggestions shown at once; the list scrolls past these.
pub(crate) const ROWS: usize = 8;

/// What the last keys mean for the list.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) enum Suggest {
    #[default]
    Nothing,
    /// A name grew or shrank: suggest once it is two letters long (at once after `$`).
    Update,
    /// Ctrl+Space: suggest whatever the word.
    Force,
}

/// One pane's list: open or not, what typing asked for, the rows last painted.
#[derive(Default)]
pub(crate) struct Suggestions {
    pub(crate) popup: Option<Popup>,
    pub(crate) want: Suggest,
    /// The data frame whose columns were asked of R2 for the list.
    pub(crate) awaiting: Option<String>,
    rows: Vec<Rect>,
    /// The box was last painted under its line (so a hint goes above).
    pub(crate) below: bool,
    /// Where the box was last painted, for the hint to keep clear of.
    pub(crate) shown: Option<Rect>,
}

/// What to show while typing a call's arguments.
pub(crate) struct Hint {
    pub(crate) name: String,
    pub(crate) args: Vec<String>,
    pub(crate) about: String,
    /// The argument being typed: its place in `args`.
    pub(crate) at: Option<usize>,
}

/// What one event did to the list.
pub(crate) enum Used {
    /// Not the list's: the pane handles it as usual.
    No,
    /// Used up by the list.
    Yes,
    /// A suggestion was chosen: put `text` in place of the word from column `start`.
    Accept { start: usize, text: String },
}

impl Suggestions {
    /// Typing goes on to the pane and asks for the list again; arrows, Tab,
    /// Enter and Esc work the open list; anything else closes it.
    pub(crate) fn input(&mut self, ev: &InputEvent) -> Used {
        match *ev {
            InputEvent::Char(ch) => {
                if ch.is_alphanumeric() || ch == '.' || ch == '_' || ch == '$' { self.want = Suggest::Update; }
                else { self.close(); }
                Used::No
            }
            InputEvent::Key { code: KeyCode::Space, mods, pressed: true } if mods.ctrl => {
                self.want = Suggest::Force;
                Used::Yes
            }
            InputEvent::Key { code, mods, pressed: true } if self.popup.is_some() => {
                let p = self.popup.as_mut().expect("open");
                match code {
                    KeyCode::Down => p.step(1, ROWS),
                    KeyCode::Up => p.step(-1, ROWS),
                    KeyCode::PageDown => p.step(ROWS as isize - 1, ROWS),
                    KeyCode::PageUp => p.step(-(ROWS as isize - 1), ROWS),
                    KeyCode::Tab | KeyCode::Enter if !mods.ctrl => return self.accept(),
                    KeyCode::Escape => self.close(),
                    KeyCode::Backspace => { self.want = Suggest::Update; return Used::No; }
                    _ => { self.close(); return Used::No; }
                }
                Used::Yes
            }
            InputEvent::MouseDown { button: MouseButton::Left, pos } if self.popup.is_some() => {
                if let Some(i) = self.rows.iter().position(|r| inside(*r, pos.x, pos.y)) {
                    let p = self.popup.as_mut().expect("open");
                    p.sel = p.top + i;
                    return self.accept();
                }
                self.close();
                Used::No
            }
            _ => Used::No,
        }
    }

    pub(crate) fn close(&mut self) {
        self.popup = None;
        self.want = Suggest::Nothing;
    }

    fn accept(&mut self) -> Used {
        let Some(p) = self.popup.take() else { return Used::Yes };
        self.want = Suggest::Nothing;
        match p.chosen() {
            Some(item) => Used::Accept { start: p.ctx.start, text: item.text.clone() },
            None => Used::Yes,
        }
    }

    /// The box, under the word that starts at `word_x` on the line whose top
    /// is `line_y` (above it when `area` has no room below).
    pub(crate) fn paint(&mut self, word_x: f32, line_y: f32, area: Rect, frame: &mut Frame, renderer: &mut Renderer, theme: &Theme) {
        self.rows.clear();
        self.shown = None;
        let Some(q) = &self.popup else { return };
        let (cell_w, line_h) = renderer.cell_metrics(theme.fs());
        let size = theme.fs();
        let (bg, fg) = (theme.window_background, theme.console_output);
        let shown = q.items.len().min(ROWS);
        let name_w = q.items.iter().map(|i| i.text.chars().count()).max().unwrap_or(0);
        let kind_w = q.items.iter().map(|i| i.kind.chars().count()).max().unwrap_or(0);
        let row_h = line_h + 2.0;
        let w = ((name_w + kind_w + 4) as f32 * cell_w).min(area.w - 8.0);
        let h = shown as f32 * row_h + 4.0;
        let x = word_x.min(area.x + area.w - w - 4.0).max(area.x + 4.0);
        let below = line_y + line_h;
        self.below = below + h <= area.y + area.h || line_y - h < area.y;
        let y = if self.below { below } else { line_y - h };
        self.shown = Some(Rect { x, y, w, h });
        frame.paint_rect(x - 1.0, y - 1.0, w + 2.0, h + 2.0, mix(bg, fg, 0.35));
        frame.paint_rect(x, y, w, h, mix(bg, fg, 0.10));
        let clip = x + w - cell_w / 2.0;
        for (k, item) in q.items.iter().enumerate().skip(q.top).take(shown) {
            let r = Rect { x, y: y + 2.0 + (k - q.top) as f32 * row_h, w, h: row_h };
            let chosen = k == q.sel;
            if chosen { frame.paint_rect(r.x, r.y, r.w, r.h, theme.console_selection_bg); }
            let (name_c, kind_c) = if chosen { (theme.console_selection_fg, theme.console_selection_fg) }
                                   else { (theme.console_input, mix(fg, bg, 0.45)) };
            let base = r.y + 1.0 + line_h * 0.8;
            for (j, ch) in item.text.chars().enumerate() {
                frame.paint_glyph_clipped(renderer, r.x + (j + 1) as f32 * cell_w, base, ch, size, name_c, clip);
            }
            let kx = r.x + (name_w + 3) as f32 * cell_w;
            for (j, ch) in item.kind.chars().enumerate() {
                frame.paint_glyph_clipped(renderer, kx + j as f32 * cell_w, base, ch, size, kind_c, clip);
            }
            self.rows.push(r);
        }
    }
}

impl Gui {
    /// The list for the word at column `col` of `text` (line `line` of its
    /// pane), when typing asked for one. `words`: names already written there.
    /// After `df$` with `df`'s columns not yet known, R2 is asked for them
    /// and the list waits for the reply.
    /// `call`: the call the caret is in, whose argument names come first.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn suggest(&mut self, sug: &mut Suggestions, text: &str, line: usize, col: usize, state: LineState, words: &[String],
                          call: Option<&Call>) {
        let mode = std::mem::take(&mut sug.want);
        if mode == Suggest::Nothing { return; }
        let Some(ctx) = complete::context(text, col, state) else { sug.popup = None; return };
        if mode == Suggest::Update && ctx.column_of.is_none() && ctx.prefix.chars().count() < 2 { sug.popup = None; return; }
        let items = match &ctx.column_of {
            Some(df) => match self.columns.get(df) {
                Some(cols) => complete::matches(&ctx.prefix, cols.iter().map(|c| (c.as_str(), "column"))),
                None => {
                    if sug.awaiting.as_deref() != Some(df.as_str()) {
                        sug.awaiting = Some(df.clone());
                        self.session.value(&format!("names({df})"), Req::Columns { df: df.clone() });
                    }
                    sug.popup = None;
                    return;
                }
            },
            None => {
                // the word being typed is in the text too: not a suggestion for itself
                let whole: String = ctx.prefix.chars().chain(text.chars().skip(col).take_while(|c| c.is_alphanumeric() || *c == '.' || *c == '_')).collect();
                let words = words.iter().filter(|w| **w != whole);
                let vars = self.env.rows.iter().map(|r| {
                    let kind = if r.is_data_frame() { "data" } else if r.group.to_lowercase().contains("function") { "function" } else { "variable" };
                    (r.name.as_str(), kind)
                });
                // inside a call, its argument names first, as `na.rm = `
                let args: Vec<String> = call.and_then(|c| self.signatures.get(&c.name)).and_then(|s| s.as_ref())
                    .map(|(a, _)| a.iter().map(|a| complete::arg_name(a)).filter(|n| *n != "...").map(|n| format!("{n} = ")).collect())
                    .unwrap_or_default();
                let names: Vec<(&str, &'static str)> = args.iter().map(|a| (a.as_str(), "argument"))
                    .chain(vars)
                    .chain(complete::keywords().map(|k| (k, "keyword")))
                    .chain(words.map(|w| (w.as_str(), "in script")))
                    .collect();
                complete::matches(&ctx.prefix, names)
            }
        };
        sug.popup = open(line, ctx, items);
    }

    /// `names(df)` came back: keep it, and show the columns where still wanted.
    pub(crate) fn columns_reply(&mut self, df: String, body: &sakha_engine::Value) {
        let names: Vec<String> = body["value"]["values"].as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
        self.columns.insert(df.clone(), names);
        let wake = |s: &mut Suggestions| if s.awaiting.as_deref() == Some(df.as_str()) { s.awaiting = None; s.want = Suggest::Update; };
        wake(&mut self.console_suggest);
        for t in &mut self.source.tabs {
            if let crate::source_view::Tab::Script(s) = t { wake(&mut s.sug); }
        }
        self.script_suggestions();
        self.console_suggestions();
    }
}

impl Gui {
    /// The Console prompt's list, when typing asked for it: its words are
    /// the names in the commands already run.
    pub(crate) fn console_suggestions(&mut self) {
        if self.console_suggest.want == Suggest::Nothing { return; }
        let line = self.input.current.clone();
        let before = &line[..self.input.cursor.min(line.len())];
        let col = before.chars().count();
        let call = complete::call_at(before, LineState::default());
        let words = complete::words_in(self.buffer.history());
        let mut sug = std::mem::take(&mut self.console_suggest);
        self.suggest(&mut sug, &line, 0, col, LineState::default(), &words, call.as_ref());
        self.console_suggest = sug;
    }

    /// The hint for the call open before the caret (`before`, the code up to
    /// it), once R2 has said what the function takes. The first time a
    /// function is met, R2 is asked with `args()`.
    pub(crate) fn call_hint(&mut self, before: &str, state: LineState) -> Option<Hint> {
        let call = complete::call_at(before, state)?;
        match self.signatures.get(&call.name) {
            Some(Some((args, about))) => {
                let at = complete::arg_at(before, &call, args);
                Some(Hint { name: call.name, args: args.clone(), about: about.clone(), at })
            }
            Some(None) => None,
            None => {
                self.signatures.insert(call.name.clone(), None);
                self.session.value(&format!("args({})", call.name), Req::Args { name: call.name });
                None
            }
        }
    }

    /// `args(name)` came back: keep what the function takes (nothing, for
    /// what is not a function).
    pub(crate) fn args_reply(&mut self, name: String, body: &sakha_engine::Value) {
        let parsed = body["value"]["text"].as_str().and_then(complete::parse_args);
        self.signatures.insert(name, parsed);
        // argument names may now go on an open list
        if let Some(crate::source_view::Tab::Script(s)) = self.source.tabs.get_mut(self.source.active) {
            if s.sug.popup.is_some() { s.sug.want = Suggest::Update; }
        }
        if self.console_suggest.popup.is_some() { self.console_suggest.want = Suggest::Update; }
        self.script_suggestions();
        self.console_suggestions();
    }
}

/// The hint, a line or two beside the line whose top is `line_y`: the call
/// with the argument being typed marked, and what the function does. Above
/// the line, unless the list of suggestions is there or there is no room;
/// never over the list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_hint(hint: &Hint, x: f32, line_y: f32, area: Rect, list: &Suggestions, frame: &mut Frame, renderer: &mut Renderer, theme: &Theme) {
    let above = list.shown.is_none() || list.below;
    let (cell_w, line_h) = renderer.cell_metrics(theme.fs());
    let size = theme.fs();
    let (bg, fg) = (theme.window_background, theme.console_output);
    // the call as pieces, the marked one in its own colour
    let mut pieces: Vec<(String, bool)> = vec![(format!("{}(", hint.name), false)];
    for (i, a) in hint.args.iter().enumerate() {
        if i > 0 { pieces.push((", ".into(), false)); }
        pieces.push((a.replace("<default>", "…"), hint.at == Some(i)));
    }
    pieces.push((")".into(), false));
    let call_w = pieces.iter().map(|(p, _)| p.chars().count()).sum::<usize>();
    let lines = if hint.about.is_empty() { 1 } else { 2 };
    let max_cols = ((area.w - 16.0) / cell_w).floor().max(10.0) as usize;
    let cols = call_w.max(hint.about.chars().count()).min(max_cols) + 2;
    let (w, h) = (cols as f32 * cell_w, lines as f32 * line_h + 6.0);
    let x = x.min(area.x + area.w - w - 4.0).max(area.x + 4.0);
    let up = line_y - h - 2.0;
    let down = line_y + line_h + 2.0;
    let mut y = if (above && up >= area.y) || down + h > area.y + area.h { up } else { down };
    // the same side as the list: beyond it
    if let Some(l) = list.shown {
        if y < l.y + l.h + 2.0 && y + h > l.y - 2.0 { y = if y >= line_y { l.y + l.h + 3.0 } else { l.y - h - 3.0 }; }
    }
    frame.paint_rect(x - 1.0, y - 1.0, w + 2.0, h + 2.0, mix(bg, fg, 0.30));
    frame.paint_rect(x, y, w, h, mix(bg, fg, 0.06));
    let clip = x + w - cell_w / 2.0;
    let base = y + 3.0 + line_h * 0.8;
    let mut col = 1usize;
    for (p, marked) in &pieces {
        if *marked {
            let pw = p.chars().count() as f32 * cell_w;
            frame.paint_rect(x + col as f32 * cell_w, y + 3.0, pw.min((clip - x - col as f32 * cell_w).max(0.0)), line_h, theme.console_selection_bg);
        }
        let colour = if *marked { theme.console_selection_fg } else { theme.console_input };
        for ch in p.chars() {
            frame.paint_glyph_clipped(renderer, x + col as f32 * cell_w, base, ch, size, colour, clip);
            col += 1;
        }
    }
    if lines == 2 {
        for (j, ch) in hint.about.chars().enumerate() {
            frame.paint_glyph_clipped(renderer, x + (j + 1) as f32 * cell_w, base + line_h, ch, size, mix(fg, bg, 0.4), clip);
        }
    }
}

fn open(line: usize, ctx: Context, items: Vec<complete::Item>) -> Option<Popup> {
    (!items.is_empty()).then_some(Popup { line, ctx, items, sel: 0, top: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use r2_editor::complete::Item;
    use r2_ui::Mods;

    fn key(code: KeyCode, ctrl: bool) -> [InputEvent; 2] {
        let mods = Mods { ctrl, ..Mods::default() };
        [InputEvent::Key { code, mods, pressed: true }, InputEvent::Key { code, mods, pressed: false }]
    }
    fn open_on(s: &mut Suggestions, names: &[&str]) {
        let ctx = complete::context("fu", 2, LineState::default()).unwrap();
        let items = names.iter().map(|n| Item { text: n.to_string(), kind: "keyword" }).collect();
        s.popup = open(0, ctx, items);
    }
    /// Feed events; what was accepted, if anything.
    fn feed(s: &mut Suggestions, evs: &[InputEvent]) -> Vec<String> {
        let mut got = vec![];
        for e in evs { if let Used::Accept { text, .. } = s.input(e) { got.push(text); } }
        got
    }

    #[test]
    fn esc_closes_and_ctrl_space_asks_again_without_choosing() {
        let mut s = Suggestions::default();
        open_on(&mut s, &["function"]);
        assert!(feed(&mut s, &key(KeyCode::Escape, false)).is_empty());
        assert!(s.popup.is_none());
        assert!(feed(&mut s, &key(KeyCode::Space, true)).is_empty());
        assert_eq!(s.want, Suggest::Force);
        // reopened by the app; nothing is chosen until Enter or Tab
        open_on(&mut s, &["function"]);
        assert!(s.popup.is_some());
    }

    #[test]
    fn enter_or_tab_chooses_arrows_move() {
        let mut s = Suggestions::default();
        open_on(&mut s, &["function", "fufu"]);
        assert!(feed(&mut s, &key(KeyCode::Down, false)).is_empty());
        assert_eq!(feed(&mut s, &key(KeyCode::Tab, false)), ["fufu"]);
        assert!(s.popup.is_none());
        open_on(&mut s, &["function"]);
        assert_eq!(feed(&mut s, &key(KeyCode::Enter, false)), ["function"]);
        // Ctrl+Enter runs the line: it closes the list and goes on to the editor
        open_on(&mut s, &["function"]);
        assert!(matches!(s.input(&key(KeyCode::Enter, true)[0]), Used::No));
        assert!(s.popup.is_none());
    }

    #[test]
    fn typing_asks_again_other_characters_close() {
        let mut s = Suggestions::default();
        assert!(matches!(s.input(&InputEvent::Char('m')), Used::No));
        assert_eq!(s.want, Suggest::Update);
        open_on(&mut s, &["function"]);
        assert!(matches!(s.input(&InputEvent::Char('(')), Used::No));
        assert!(s.popup.is_none());
        assert_eq!(s.want, Suggest::Nothing);
        // with the list closed, Enter is the editor's
        assert!(matches!(s.input(&key(KeyCode::Enter, false)[0]), Used::No));
    }
}
