//! Sakha's analysis options, as jamovi's: a panel on the left of the
//! results, where the user picks variables for each role. Each pick runs the
//! analysis again at once, and its result in the report changes in place;
//! there is no Run button. Done closes the panel and keeps the result, whose
//! Options button opens the panel again.
//!
//! The variables offered are only those the role can take; no code to type.

use r2_ui::{Frame, InputEvent, KeyCode, MouseButton, Rect, Renderer, Theme};
use sakha_core::analysis::{Accepts, Analysis};
use sakha_core::profile::ColumnProfile;
use sakha_engine::json;

use crate::session::Req;
use crate::ui::{button, inside, mix, text, wrap};
use crate::Gui;

/// The panel's width in cells.
pub(crate) const PANEL_W: usize = 46;

pub(crate) struct AnalysisDialog {
    pub(crate) a: &'static Analysis,
    /// Picked columns, one list per role.
    picks: Vec<Vec<usize>>,
    /// The role being filled.
    role: usize,
    /// A typed role's text.
    typed: String,
    /// What is still needed, or why R2 cannot run it.
    message: String,
    scroll: usize,
    /// The result these options make, once they first made one.
    pub(crate) live: Option<u64>,
    roles: Vec<Rect>,
    vars: Vec<(Rect, usize)>,
    done: Option<Rect>,
    list: Option<Rect>,
    area: Option<Rect>,
}

enum Outcome { Stay, Changed, Close }

impl AnalysisDialog {
    /// Options for `a`; the selected variable fills the first role it fits.
    pub(crate) fn new(a: &'static Analysis, cols: &[ColumnProfile], selected: Option<usize>) -> AnalysisDialog {
        let mut picks = vec![vec![]; a.roles.len()];
        let mut role = 0;
        if let Some(i) = selected {
            if let Some(k) = a.roles.iter().position(|r| cols.get(i).is_some_and(|c| r.accepts.takes(c))) {
                picks[k].push(i);
                role = (k + 1).min(a.roles.len() - 1);
            }
        }
        let typed = a.roles.iter().find_map(|r| if let Accepts::Typed(d) = r.accepts { Some(d.to_string()) } else { None }).unwrap_or_default();
        AnalysisDialog { a, picks, role, typed, message: String::new(), scroll: 0, live: None, roles: vec![], vars: vec![],
                         done: None, list: None, area: None }
    }

    /// The options of result `uid`, as they were picked: by name, so they
    /// still hold if the columns moved.
    pub(crate) fn reopen(a: &'static Analysis, cols: &[ColumnProfile], names: &[Vec<String>], typed: &str, uid: u64) -> AnalysisDialog {
        let mut d = AnalysisDialog::new(a, cols, None);
        for (k, role) in names.iter().enumerate().take(d.picks.len()) {
            d.picks[k] = role.iter().filter_map(|n| cols.iter().position(|c| &c.name == n)).collect();
        }
        if !typed.is_empty() { d.typed = typed.to_string(); }
        d.role = d.picks.iter().position(Vec::is_empty).unwrap_or(0);
        d.live = Some(uid);
        d
    }

    /// The picks by name, as a result keeps them.
    fn names(&self, cols: &[ColumnProfile]) -> Vec<Vec<String>> {
        self.picks.iter().map(|p| p.iter().filter_map(|&i| cols.get(i)).map(|c| c.name.clone()).collect()).collect()
    }

    fn toggle(&mut self, col: usize) {
        let r = self.a.roles[self.role];
        let p = &mut self.picks[self.role];
        if r.many {
            if let Some(k) = p.iter().position(|&c| c == col) { p.remove(k); } else { p.push(col); }
        } else if p.first() == Some(&col) {
            p.clear();
        } else {
            *p = vec![col];
            // on to the next role that is still empty
            if let Some(n) = (0..self.a.roles.len()).find(|&k| self.picks[k].is_empty() && !matches!(self.a.roles[k].accepts, Accepts::Typed(_))) {
                self.role = n;
            }
        }
    }

    fn input(&mut self, events: &[InputEvent], mouse: (f32, f32)) -> Outcome {
        let typed_role = matches!(self.a.roles[self.role].accepts, Accepts::Typed(_));
        let mut out = Outcome::Stay;
        for ev in events {
            match *ev {
                InputEvent::Key { code: KeyCode::Escape | KeyCode::Enter, pressed: true, .. } => return Outcome::Close,
                InputEvent::Key { code: KeyCode::Backspace, pressed: true, .. } if typed_role => { self.typed.pop(); out = Outcome::Changed; }
                InputEvent::Char(ch) if typed_role && (ch.is_ascii_digit() || matches!(ch, '.' | '-' | 'e')) => { self.typed.push(ch); out = Outcome::Changed; }
                InputEvent::Scroll { dy } if self.list.is_some_and(|r| inside(r, mouse.0, mouse.1)) => {
                    self.scroll = if dy > 0.0 { self.scroll.saturating_sub(2) } else { self.scroll + 2 };
                }
                InputEvent::MouseDown { button: MouseButton::Left, pos } => {
                    let hit = |r: &Option<Rect>| r.is_some_and(|r| inside(r, pos.x, pos.y));
                    if hit(&self.done) { return Outcome::Close; }
                    if let Some(k) = self.roles.iter().position(|r| inside(*r, pos.x, pos.y)) { self.role = k; self.scroll = 0; }
                    else if let Some(&(_, c)) = self.vars.iter().find(|(r, _)| inside(*r, pos.x, pos.y)) { self.toggle(c); out = Outcome::Changed; }
                }
                _ => {}
            }
        }
        out
    }

    /// The panel, filling `b`: the question, the roles, the variables the
    /// chosen role can take, and what is still needed.
    fn paint(&mut self, cols: &[ColumnProfile], b: Rect, frame: &mut Frame, renderer: &mut Renderer, theme: &Theme) {
        let (cw, lh) = renderer.cell_metrics(theme.fs());
        let (bg, fg, size) = (theme.window_background, theme.console_output, theme.fs());
        let dim = mix(fg, bg, 0.45);
        self.area = Some(b);
        frame.paint_rect(b.x, b.y, b.w, b.h, mix(bg, fg, 0.05));
        frame.paint_rect(b.x + b.w - 1.0, b.y, 1.0, b.h, mix(bg, fg, 0.25));
        let inner = b.x + b.w - 8.0;

        // head: the title and Done
        let head_h = lh + 10.0;
        frame.paint_rect(b.x, b.y, b.w, head_h, mix(bg, fg, 0.10));
        let done = Rect { x: inner - 7.0 * cw, y: b.y + 3.0, w: 7.0 * cw, h: head_h - 6.0 };
        button(frame, renderer, theme, done, "Done", true);
        self.done = Some(done);
        text(frame, renderer, b.x + 8.0, b.y + 5.0 + lh * 0.8, self.a.title, size, theme.console_banner, cw, done.x - 6.0);
        let mut y = b.y + head_h + 6.0;
        for line in wrap(self.a.question, ((b.w - 16.0) / cw) as usize) {
            text(frame, renderer, b.x + 8.0, y + lh * 0.8, &line, size, fg, cw, inner);
            y += lh;
        }
        y += 6.0;

        // the roles, each with what it holds; the chosen one is filled from the list
        self.roles.clear();
        for (k, role) in self.a.roles.iter().enumerate() {
            let r = Rect { x: b.x + 8.0, y, w: b.w - 16.0, h: 2.0 * lh + 8.0 };
            let on = k == self.role;
            frame.paint_rect(r.x, r.y, r.w, r.h, if on { theme.console_selection_bg } else { mix(bg, fg, 0.08) });
            let ink = if on { theme.console_selection_fg } else { fg };
            text(frame, renderer, r.x + 6.0, r.y + 3.0 + lh * 0.8, role.label, size, if on { ink } else { dim }, cw, r.x + r.w);
            let held = match role.accepts {
                Accepts::Typed(_) => format!("{}_", self.typed),
                _ => {
                    let names: Vec<&str> = self.picks[k].iter().filter_map(|&i| cols.get(i)).map(|c| c.name.as_str()).collect();
                    if names.is_empty() { "choose below".to_string() } else { names.join(", ") }
                }
            };
            text(frame, renderer, r.x + 6.0, r.y + 3.0 + lh * 1.8, &held, size, ink, cw, r.x + r.w);
            self.roles.push(r);
            y += r.h + 6.0;
        }

        // the message at the foot, so the list takes the rest
        let lines = wrap(&self.message, ((b.w - 16.0) / cw) as usize);
        let foot = lines.len() as f32 * lh + if lines.is_empty() { 4.0 } else { 12.0 };
        let list = Rect { x: b.x + 8.0, y: y + lh * 1.2, w: b.w - 16.0, h: (b.y + b.h - foot - y - lh * 1.2).max(lh) };
        let accepts = self.a.roles[self.role].accepts;
        let label = self.a.roles[self.role].label;
        let hint = match accepts {
            Accepts::Typed(_) => format!("{label}: type a number."),
            _ if self.a.roles[self.role].many => format!("{label}: click to add or take out."),
            _ => format!("{label}: click one."),
        };
        text(frame, renderer, list.x, y + lh * 0.8, &hint, size, dim, cw, inner);
        self.list = Some(list);
        frame.paint_rect(list.x, list.y, list.w, list.h, mix(bg, fg, 0.02));
        self.vars.clear();
        if !matches!(accepts, Accepts::Typed(_)) {
            let offered: Vec<usize> = (0..cols.len()).filter(|&i| accepts.takes(&cols[i])).collect();
            if offered.is_empty() {
                let note = if cols.iter().any(|c| !c.ready) { "Sakha is still reading the variables…" } else { "No variable in this dataset fits." };
                text(frame, renderer, list.x + 6.0, list.y + lh * 0.8, note, size, dim, cw, list.x + list.w);
            }
            let fit = (list.h / lh).floor().max(1.0) as usize;
            self.scroll = self.scroll.min(offered.len().saturating_sub(fit));
            for (row, &i) in offered.iter().skip(self.scroll).take(fit).enumerate() {
                let r = Rect { x: list.x, y: list.y + row as f32 * lh, w: list.w, h: lh };
                let picked = self.picks[self.role].contains(&i);
                if picked { frame.paint_rect(r.x, r.y, r.w, r.h, theme.console_selection_bg); }
                let ink = if picked { theme.console_selection_fg } else { fg };
                text(frame, renderer, r.x + 6.0, r.y + lh * 0.8, &format!("{}  ({})", cols[i].name, cols[i].kind.label()), size, ink, cw, r.x + r.w);
                self.vars.push((r, i));
            }
        }
        let mut fy = b.y + b.h - foot + 8.0;
        // what is still to choose is a step, not an error
        let ink = if self.message.starts_with("Choose") { theme.console_banner } else { theme.console_error };
        for line in lines {
            text(frame, renderer, b.x + 8.0, fy + lh * 0.8, &line, size, ink, cw, inner);
            fy += lh;
        }
    }
}

impl Gui {
    /// The panel's keys, and clicks on it; the rest of Sakha takes the others.
    pub(crate) fn sakha_dialog_input(&mut self, events: &[InputEvent]) {
        let mouse = self.mouse;
        let Some(d) = self.sakha.dialog.as_mut() else { return };
        // clicks elsewhere are the report's
        let area = d.area;
        let mine: Vec<InputEvent> = events.iter().filter(|e| match e {
            InputEvent::MouseDown { pos, .. } => area.is_some_and(|r| inside(r, pos.x, pos.y)),
            InputEvent::Scroll { .. } => area.is_some_and(|r| inside(r, mouse.0, mouse.1)),
            _ => true,
        }).cloned().collect();
        match d.input(&mine, mouse) {
            Outcome::Stay => {}
            Outcome::Changed => self.options_changed(),
            Outcome::Close => self.close_options(),
        }
    }

    /// The options are done: the panel goes, the result stays.
    pub(crate) fn close_options(&mut self) {
        self.sakha.dialog = None;
    }

    /// Open the panel for `a`, and run it at once if the selected variable
    /// already makes it complete.
    pub(crate) fn open_options(&mut self, d: AnalysisDialog) {
        self.sakha.dialog = Some(d);
        self.sakha.face = crate::sakha_view::Face::Results;
        self.options_changed();
    }

    /// A pick changed: run the analysis again on what is picked now, into
    /// the same result; or say what it still needs.
    pub(crate) fn options_changed(&mut self) {
        let Some(df) = self.sakha.df.clone() else { return };
        let cols = self.sakha.cols.clone();
        let Some(d) = self.sakha.dialog.as_mut() else { return };
        let names = d.names(&cols);
        let typed = d.typed.clone();
        let a = d.a;
        let live = d.live;
        let built = a.build(&df, &cols, &d.picks, &d.typed);
        d.message = built.as_ref().err().cloned().unwrap_or_default();
        match built {
            Err(m) => {
                if let Some(r) = live.and_then(|u| self.sakha.result_mut(u)) {
                    // its step is claimed by its key first: the code is about to go
                    let (key, title, code) = (format!("res:{}", r.uid), r.title.clone(), r.code.clone());
                    r.waiting(&m);
                    r.picks = names;
                    if !code.is_empty() { self.sakha.script.replace_step(&key, &code.join("\n"), &title, &code); }
                }
            }
            Ok(built) => {
                let code = built.code.join("\n");
                let title = built.title.clone();
                // the step the result had, to change in place
                let old = live.and_then(|u| self.sakha.result(u)).map(|r| r.code.join("\n")).unwrap_or_default();
                let uid = match live.filter(|u| self.sakha.result(*u).is_some()) {
                    Some(uid) => {
                        let Some(r) = self.sakha.result_mut(uid) else { return };
                        if r.code.join("\n") == code && !r.output.is_empty() { r.picks = names; return; }
                        let busy = r.running;
                        r.update(built);
                        r.picks = names;
                        r.typed = typed;
                        if busy { r.again = true; } else { self.session.send("eval", json!({ "code": code }), Req::Analysis { rid: uid }); }
                        uid
                    }
                    None => {
                        let uid = self.sakha.push_result(a, built);
                        if let Some(r) = self.sakha.result_mut(uid) { r.picks = names; r.typed = typed; }
                        if let Some(d) = self.sakha.dialog.as_mut() { d.live = Some(uid); }
                        self.session.send("eval", json!({ "code": code }), Req::Analysis { rid: uid });
                        uid
                    }
                };
                // one step in the script per result: its latest code
                let lines: Vec<String> = code.lines().map(str::to_string).collect();
                self.sakha.script.replace_step(&format!("res:{uid}"), &old, &title, &lines);
                self.sakha.dirty = true;
                self.sakha.report.jump_to(uid);
                self.sakha.selected = None;
            }
        }
    }

    /// The panel, in `area` (the left of Sakha's body), while it is open.
    pub(crate) fn paint_sakha_dialog(&mut self, area: Rect, frame: &mut Frame, renderer: &mut Renderer, theme: &Theme) {
        let cols = &self.sakha.cols;
        if let Some(d) = self.sakha.dialog.as_mut() { d.paint(cols, area, frame, renderer, theme); }
    }
}
