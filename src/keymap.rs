//! Keyboard shortcuts: the actions, their default keys, the user's changes (setting `keys`) and matching.
//! Fixed (not changeable): Esc, Enter, `/`, `?`, Tab, mouse buttons, wheel.
use eframe::egui::{self, Key};

/// One key with its modifiers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bind {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Bind {
    const fn k(key: Key) -> Bind {
        Bind { key, ctrl: false, alt: false, shift: false }
    }
    const fn ctrl(key: Key) -> Bind {
        Bind { key, ctrl: true, alt: false, shift: false }
    }
    const fn alt(key: Key) -> Bind {
        Bind { key, ctrl: false, alt: true, shift: false }
    }

    /// Text of the key chip, e.g. `Ctrl + ←`.
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl + ");
        }
        if self.alt {
            s.push_str("Alt + ");
        }
        if self.shift {
            s.push_str("Shift + ");
        }
        s.push_str(&key_text(self.key));
        s
    }

    fn to_str(self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("ctrl+");
        }
        if self.alt {
            s.push_str("alt+");
        }
        if self.shift {
            s.push_str("shift+");
        }
        s.push_str(self.key.name());
        s
    }

    fn parse(s: &str) -> Option<Bind> {
        let mut rest = s;
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        loop {
            if let Some(r) = rest.strip_prefix("ctrl+") {
                ctrl = true;
                rest = r;
            } else if let Some(r) = rest.strip_prefix("alt+") {
                alt = true;
                rest = r;
            } else if let Some(r) = rest.strip_prefix("shift+") {
                shift = true;
                rest = r;
            } else {
                break;
            }
        }
        if rest == "-" {
            return None; // empty slot marker (`to_setting`); egui would read it as Key::Minus (R247). A real Minus key is saved as `Minus`
        }
        Key::from_name(rest).map(|key| Bind { key, ctrl, alt, shift })
    }
}

fn key_text(k: Key) -> String {
    match k {
        Key::ArrowLeft => "\u{2190}".to_string(),
        Key::ArrowRight => "\u{2192}".to_string(),
        Key::ArrowUp => "\u{2191}".to_string(),
        Key::ArrowDown => "\u{2193}".to_string(),
        Key::Semicolon => ";".to_string(),
        _ => k.name().to_string(),
    }
}

/// Keys that cannot be assigned (they have a fixed job).
pub fn reserved(k: Key) -> bool {
    matches!(k, Key::Escape | Key::Enter | Key::Slash | Key::Tab)
}

pub const N: usize = 26;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Play,
    Next,
    Prev,
    LyrPrev,
    LyrNext,
    Pane,
    Remove,
    FullSearch,
    Maximise,
    TabPrev,
    TabNext,
    Out,
    In,
    Down,
    Up,
    Back,
    Fwd,
    FocusPane,
    Jump,
    Names,
    Compact,
    Rescan,
    Close,
    LowCpu,
    LyrTl,
    LyrGl,
}

pub const ALL: [Act; N] = [
    Act::Play,
    Act::Next,
    Act::Prev,
    Act::LyrPrev,
    Act::LyrNext,
    Act::Pane,
    Act::Remove,
    Act::FullSearch,
    Act::Maximise,
    Act::TabPrev,
    Act::TabNext,
    Act::Out,
    Act::In,
    Act::Down,
    Act::Up,
    Act::Back,
    Act::Fwd,
    Act::FocusPane,
    Act::Jump,
    Act::Names,
    Act::Compact,
    Act::Rescan,
    Act::Close,
    Act::LowCpu,
    Act::LyrTl,
    Act::LyrGl,
];

impl Act {
    fn id(self) -> &'static str {
        match self {
            Act::Play => "play",
            Act::Next => "next",
            Act::Prev => "prev",
            Act::LyrPrev => "lyrprev",
            Act::LyrNext => "lyrnext",
            Act::Pane => "pane",
            Act::Remove => "remove",
            Act::FullSearch => "fullsearch",
            Act::Maximise => "maximise",
            Act::TabPrev => "tabprev",
            Act::TabNext => "tabnext",
            Act::Out => "out",
            Act::In => "in",
            Act::Down => "down",
            Act::Up => "up",
            Act::Back => "back",
            Act::Fwd => "fwd",
            Act::FocusPane => "focuspane",
            Act::Jump => "jump",
            Act::Names => "names",
            Act::Compact => "compact",
            Act::Rescan => "rescan",
            Act::Close => "close",
            Act::LowCpu => "lowcpu",
            Act::LyrTl => "lyrtl",
            Act::LyrGl => "lyrgl",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Act::Play => "Play / pause",
            Act::Next => "Next song",
            Act::Prev => "Previous song",
            Act::LyrPrev => "Previous lyric line",
            Act::LyrNext => "Next lyric line",
            Act::Pane => "Queue / Lyrics",
            Act::Remove => "Remove the focused row",
            Act::FullSearch => "Full search on / off",
            Act::Maximise => "Maximise / phone size",
            Act::TabPrev => "Previous tab",
            Act::TabNext => "Next tab",
            Act::Out => "Up one level",
            Act::In => "Go inside",
            Act::Down => "Move down the rows",
            Act::Up => "Move up the rows",
            Act::Back => "Back",
            Act::Fwd => "Forward",
            Act::FocusPane => "Move focus between panes",
            Act::Jump => "Jump between library and queue",
            Act::Names => "File names / tag titles",
            Act::Compact => "Compact mode (symbols)",
            Act::Rescan => "Quick rescan of the library",
            Act::Close => "Close / drop the selection",
            Act::LowCpu => "Low CPU mode on / off",
            Act::LyrTl => "Lyrics: English translation on / off",
            Act::LyrGl => "Lyrics: word by word on / off",
        }
    }

    fn default_keys(self) -> [Option<Bind>; 2] {
        let one = |b: Bind| [Some(b), None];
        match self {
            Act::Play => one(Bind::k(Key::Space)),
            Act::Next => one(Bind::k(Key::N)),
            Act::Prev => one(Bind::k(Key::P)),
            Act::LyrPrev => one(Bind::ctrl(Key::ArrowLeft)),
            Act::LyrNext => one(Bind::ctrl(Key::ArrowRight)),
            Act::Pane => one(Bind::k(Key::W)),
            Act::Remove => [Some(Bind::k(Key::D)), Some(Bind::k(Key::Delete))],
            Act::FullSearch => one(Bind::alt(Key::F)),
            Act::Maximise => one(Bind::k(Key::F)),
            Act::TabPrev => one(Bind::k(Key::E)),
            Act::TabNext => one(Bind::k(Key::R)),
            Act::Out => one(Bind::k(Key::H)),
            Act::In => one(Bind::k(Key::L)),
            Act::Down => one(Bind::k(Key::J)),
            Act::Up => one(Bind::k(Key::K)),
            Act::Back => one(Bind::k(Key::Backspace)),
            Act::Fwd => one(Bind::k(Key::Semicolon)),
            Act::FocusPane => one(Bind::k(Key::M)),
            Act::Jump => one(Bind::k(Key::T)),
            Act::Names => one(Bind::k(Key::A)),
            Act::Compact => one(Bind::k(Key::C)),
            Act::Rescan => one(Bind::k(Key::U)),
            Act::Close => one(Bind::k(Key::Q)),
            Act::LowCpu | Act::LyrTl | Act::LyrGl => [None, None], // no default key (user 2026-12-11): set one in the `?` list
        }
    }
}

/// The keys of every action (up to two each).
#[derive(Clone)]
pub struct Keymap {
    b: [[Option<Bind>; 2]; N],
}

impl Keymap {
    pub fn defaults() -> Keymap {
        let mut b = [[None; 2]; N];
        for a in ALL {
            b[a as usize] = a.default_keys();
        }
        Keymap { b }
    }

    /// From the setting text: one `id=key<TAB>key` per line, `-` = no key (parsed in `Bind::parse`). Actions that are not listed keep their defaults.
    pub fn load(s: &str) -> Keymap {
        let mut km = Keymap::defaults();
        let mut listed: Vec<Act> = vec![];
        for line in s.lines() {
            let Some((id, rest)) = line.split_once('=') else { continue };
            let Some(a) = ALL.iter().copied().find(|a| a.id() == id) else { continue };
            let mut slots = [None; 2];
            for (i, part) in rest.split('\t').take(2).enumerate() {
                slots[i] = Bind::parse(part);
            }
            km.b[a as usize] = slots;
            km.compact(a);
            listed.push(a);
        }
        // a key held by two actions (a default added in a later version meets a saved key): the action the user changed keeps it
        let mut order: Vec<Act> = listed.clone();
        order.extend(ALL.iter().copied().filter(|a| !listed.contains(a)));
        let mut seen: Vec<Bind> = vec![];
        for a in order {
            for i in 0..2 {
                if let Some(b) = km.b[a as usize][i] {
                    if seen.contains(&b) {
                        km.b[a as usize][i] = None;
                    } else {
                        seen.push(b);
                    }
                }
            }
            km.compact(a);
        }
        km
    }

    /// Setting text with only the actions that differ from the defaults.
    pub fn to_setting(&self) -> String {
        let mut out = String::new();
        for a in ALL {
            let cur = self.b[a as usize];
            if cur == a.default_keys() {
                continue;
            }
            let t = |b: Option<Bind>| b.map_or("-".to_string(), |b| b.to_str());
            out.push_str(&format!("{}={}\t{}\n", a.id(), t(cur[0]), t(cur[1])));
        }
        out
    }

    pub fn get(&self, a: Act) -> [Option<Bind>; 2] {
        self.b[a as usize]
    }

    pub fn set(&mut self, a: Act, slot: usize, b: Option<Bind>) {
        self.b[a as usize][slot] = b;
        self.compact(a);
    }

    /// Removes `b` from whichever slot of `a` holds it.
    pub fn unbind(&mut self, a: Act, b: &Bind) {
        for s in 0..2 {
            if self.b[a as usize][s] == Some(*b) {
                self.b[a as usize][s] = None;
            }
        }
        self.compact(a);
    }

    fn compact(&mut self, a: Act) {
        let s = &mut self.b[a as usize];
        if s[0].is_none() && s[1].is_some() {
            s[0] = s[1].take();
        }
    }

    /// The action that already uses exactly this key, ignoring the slot being edited.
    pub fn owner(&self, b: &Bind, skip: (Act, usize)) -> Option<Act> {
        for a in ALL {
            for s in 0..2 {
                if (a, s) != skip && self.b[a as usize][s] == Some(*b) {
                    return Some(a);
                }
            }
        }
        None
    }

    fn shift_claims(&self, k: Key) -> bool {
        self.b.iter().flatten().flatten().any(|b| b.key == k && b.shift)
    }

    /// Bit mask of the actions whose key was pressed this frame (see `is`). Ctrl and Alt must match exactly; Shift only when a key is
    /// also bound with Shift (so a plain key still works with Shift held, as before).
    pub fn pressed(&self, ctx: &egui::Context) -> u64 {
        ctx.input(|i| {
            let m = i.modifiers;
            let ctrl = m.ctrl || m.command;
            let mut out = 0u64;
            for a in ALL {
                for b in self.b[a as usize].iter().flatten() {
                    if i.key_pressed(b.key) && b.ctrl == ctrl && b.alt == m.alt && (b.shift == m.shift || (!b.shift && !self.shift_claims(b.key))) {
                        out |= 1u64 << (a as u32);
                    }
                }
            }
            out
        })
    }

    pub fn is(mask: u64, a: Act) -> bool {
        mask & (1u64 << (a as u32)) != 0
    }
}
