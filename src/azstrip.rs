// A-Z fast scroll strip of the library list (HTML #idx + #bub, lines 200-205 and 2893-2930). Included in app.rs.
// Strip: right 10, top/bottom 6, width 20, 27 equal cells (# A..Z), 700 .62rem, #b3b3b3, cells without items .3, current letter green;
// opacity .2 s, shown while scrolling / hovering / dragging, hides 0.9 s later. Bubble: 68 px, radius 14, green, black 800 2.2rem,
// right 44, centred vertically, opacity + scale .85 -> 1 in .15 s. Shown only with >= 25 rows, >= 3 letters, no search and a name-type sort.
// Rows get 26 px padding on the right while it is on (#lw.hasidx #list).

const AZ_N: usize = 27;
const AZ_PAD: f32 = 26.0;

/// First letter of a sort key -> 0 ('#') or 1..=26 (A..Z); accents are folded like the HTML skey (NFD without marks).
fn az_fold(s: &str) -> usize {
    let Some(c) = s.chars().next() else { return 0 };
    let c = c.to_lowercase().next().unwrap_or(c);
    let b = match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' => 'd',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' => 's',
        'ť' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    };
    if b.is_ascii_lowercase() {
        (b as u8 - b'a') as usize + 1
    } else {
        0
    }
}

fn az_char(i: usize) -> char {
    if i == 0 {
        '#'
    } else {
        (b'A' + (i as u8 - 1)) as char
    }
}

impl App {
    /// Sort / view the HTML builds a key for (keyOf): name-type sorts only.
    fn az_allowed(&self) -> bool {
        if !self.search.trim().is_empty() {
            return false;
        }
        match self.tab {
            Tab::Songs => matches!(self.sorts[0].0, QSort::Title | QSort::Artist | QSort::Album | QSort::Genre | QSort::Name | QSort::Folder),
            Tab::Dir => self.sort_ctx().is_some_and(|c| self.sorts[c].0 == QSort::Name),
            t if t.grouped() => self.group.is_none(),
            _ => false,
        }
    }

    fn az_letter(&self, ri: usize) -> usize {
        match self.rows.get(ri) {
            Some(Row::Folder(f)) => az_fold(&f.name),
            Some(Row::Song(si)) => {
                let s = &self.songs[*si];
                let stem = file_stem(&s.path);
                // with O on the strip follows the English names (R116); the list itself stays in the order of the tagged text
                let rom = crate::roman::is_on();
                let t = if self.tab == Tab::Songs {
                    match self.sorts[0].0 {
                        QSort::Title => if s.title.is_empty() { stem } else if rom { crate::trans::peek(&s.title).unwrap_or_else(|| s.title.clone()) } else { s.title.clone() },
                        QSort::Artist => if rom { crate::roman::peek_artist(&s.artist).unwrap_or_else(|| s.artist.clone()) } else { s.artist.clone() },
                        QSort::Album => if rom { crate::trans::peek(&s.album).unwrap_or_else(|| s.album.clone()) } else { s.album.clone() },
                        QSort::Genre => s.genre.clone(),
                        QSort::Folder => self.sdir[*si].clone(),
                        _ => stem,
                    }
                } else {
                    stem
                };
                az_fold(&t)
            }
            _ => 0,
        }
    }

    /// Called whenever the rows are rebuilt (HTML buildIdx).
    fn az_build(&mut self) {
        self.az_first = [-1; AZ_N];
        self.az_on = false;
        self.az_cur = AZ_N;
        if self.rows.len() < 25 || !self.az_allowed() {
            return;
        }
        let mut n = 0;
        for ri in 0..self.rows.len() {
            let l = self.az_letter(ri);
            if self.az_first[l] < 0 {
                self.az_first[l] = ri as i32;
                n += 1;
            }
        }
        self.az_on = n >= 3;
    }

    /// Draws the strip and the bubble over the list `area`; dragging it asks the list to scroll (`lib_req`).
    fn az_ui(&mut self, ui: &mut egui::Ui, area: egui::Rect, off: f32) {
        if !self.az_on {
            self.az_drag = false;
            return;
        }
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        let strip = egui::Rect::from_min_max(egui::pos2(area.right() - 30.0, area.top() + 6.0), egui::pos2(area.right() - 10.0, area.bottom() - 6.0));
        let id = ui.make_persistent_id("az_strip");
        let resp = ui.interact(strip, id, egui::Sense::click_and_drag());
        let down = resp.is_pointer_button_down_on();
        if down {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                let k = (((p.y - strip.top()) / strip.height() * AZ_N as f32).floor().max(0.0) as usize).min(AZ_N - 1);
                let l = (k..AZ_N).find(|&j| self.az_first[j] >= 0).or_else(|| (0..k).rev().find(|&j| self.az_first[j] >= 0));
                if let Some(l) = l {
                    self.az_cur = l;
                    self.lib_req = Some(self.az_first[l] as f32 * 64.0);
                }
            }
            self.az_until = now + 0.9;
            self.az_bub_until = now + 0.9;
        } else {
            if self.az_drag {
                self.az_until = now + 0.9; // drag ended: hide after 0.9 s
                self.az_bub_until = now + 0.9;
            }
            if (off - self.az_last_off).abs() > 0.5 && !self.rows.is_empty() {
                // scrolling: the letter of the first row in view pops up
                let ri = ((off / 64.0).floor().max(0.0) as usize).min(self.rows.len() - 1);
                self.az_cur = self.az_letter(ri);
                self.az_until = now + 0.9;
                self.az_bub_until = now + 0.9;
            }
        }
        self.az_drag = down;
        self.az_last_off = off;
        let vis = down || resp.hovered() || now < self.az_until;
        let a = ctx.animate_bool_with_time(id.with("s"), vis, 0.2);
        let ab = ctx.animate_bool_with_time(id.with("b"), down || now < self.az_bub_until, 0.15);
        if now < self.az_until.max(self.az_bub_until) {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
        if a > 0.0 {
            let ch = strip.height() / AZ_N as f32;
            for i in 0..AZ_N {
                let c = if i == self.az_cur { ACCENT } else if self.az_first[i] < 0 { MUTED.gamma_multiply(0.3) } else { MUTED };
                ui.painter().text(egui::pos2(strip.center().x, strip.top() + ch * (i as f32 + 0.5)), egui::Align2::CENTER_CENTER, az_char(i).to_string(), bold(9.92), c.gamma_multiply(a));
            }
        }
        if ab > 0.0 && self.az_cur < AZ_N {
            let s = 0.85 + 0.15 * ab;
            let r = egui::Rect::from_center_size(egui::pos2(area.right() - 44.0 - 34.0, area.center().y), egui::vec2(68.0 * s, 68.0 * s));
            ui.painter().rect_filled(r, 14.0 * s, ACCENT.gamma_multiply(ab));
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, az_char(self.az_cur).to_string(), bold(35.2 * s), egui::Color32::BLACK.gamma_multiply(ab));
        }
    }
}
