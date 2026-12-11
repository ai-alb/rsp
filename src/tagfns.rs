// Free helpers of the tag editor (names, edit building, fill, poll, save). Moved out of taged.rs in v2.5, no change
// (same module scope via `include!`).

/// "TrackTitle" -> "Track title".
fn tag_nice(s: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() && prev_lower {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else if i == 0 {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    out
}

fn tag_clean(v: &[String]) -> Vec<String> {
    v.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// What the dialog would write. Empty = nothing changed.
fn taged_edit(e: &TagEd) -> crate::tagedit::Edit {
    let single = e.paths.len() == 1;
    let mut set: Vec<(ItemKey, Vec<String>)> = Vec::new();
    for f in &e.basic {
        let t = f.text.trim();
        if single {
            if t != f.orig.trim() {
                set.push((f.key, if t.is_empty() { vec![] } else { vec![t.to_string()] }));
            }
        } else if f.clear {
            set.push((f.key, vec![]));
        } else if !t.is_empty() {
            set.push((f.key, vec![t.to_string()]));
        }
    }
    if single {
        for x in &e.extras {
            if x.removed {
                if !x.orig.is_empty() {
                    set.push((x.key, vec![]));
                }
            } else {
                // both sides trimmed: an item stored with spaces or an empty value is not "changed" by a save the user never touched
                let now = tag_clean(&x.vals);
                if now != tag_clean(&x.orig) {
                    set.push((x.key, now));
                }
            }
        }
    } else {
        for x in &e.extras {
            if x.removed {
                if x.songs > 0 {
                    set.push((x.key, vec![]));
                }
            } else if let Some(v) = tag_clean(&x.vals).into_iter().next() {
                set.push((x.key, vec![v]));
            }
        }
    }
    crate::tagedit::Edit { set }
}

/// `!taged_edit(e).set.is_empty()` without building the edit: the Save button and the close check ask every frame.
fn taged_any(e: &TagEd) -> bool {
    let single = e.paths.len() == 1;
    for f in &e.basic {
        let t = f.text.trim();
        if single {
            if t != f.orig.trim() {
                return true;
            }
        } else if f.clear || !t.is_empty() {
            return true;
        }
    }
    for x in &e.extras {
        if single {
            if x.removed {
                if !x.orig.is_empty() {
                    return true;
                }
            } else {
                let a = x.vals.iter().map(|s| s.trim()).filter(|s| !s.is_empty());
                let b = x.orig.iter().map(|s| s.trim()).filter(|s| !s.is_empty());
                if !a.eq(b) {
                    return true;
                }
            }
        } else if x.removed {
            if x.songs > 0 {
                return true;
            }
        } else if x.vals.iter().any(|s| !s.trim().is_empty()) {
            return true;
        }
    }
    false
}

/// Fills the dialog from what was read (single song).
fn taged_fill(e: &mut TagEd, info: crate::tagedit::Info, addable: Vec<(ItemKey, String)>) {
    let multi = e.paths.len() > 1;
    e.tag_type = info.tag_type.clone();
    if !multi {
        for f in e.basic.iter_mut() {
            if let Some(it) = info.items.iter().find(|i| i.key == f.key) {
                f.orig = it.values.join("; ");
                f.text = f.orig.clone();
                f.n_orig = it.values.len();
            }
        }
    }
    for it in info.items {
        if !crate::tagedit::BASIC.contains(&it.key) {
            let vals = if multi { vec![String::new()] } else { it.values.clone() };
            let songs = if multi { it.songs } else { 0 };
            e.extras.push(TagExtra { key: it.key, label: tag_nice(&it.label), orig: it.values, vals, removed: false, songs });
        }
    }
    e.binary = info.binary;
    e.addable = addable;
}

/// The typed state of the dialog as one string: changes when any field, clear flag or item changes.
fn taged_sig(e: &TagEd) -> String {
    e.basic.iter().map(|f| format!("{}\u{1}{}\u{2}", f.text, f.clear)).chain(e.extras.iter().map(|x| format!("{}\u{1}{}\u{2}", x.vals.join("\u{3}"), x.removed))).collect()
}

/// Takes in the finished read and the finished save (with the paths the save wrote).
fn taged_poll(ctx: &egui::Context, e: &mut TagEd) -> Option<(TagDone, Vec<String>)> {
    use std::sync::mpsc::TryRecvError;
    if let Some(rx) = &e.loading {
        match rx.try_recv() {
            Ok(Ok((info, addable))) => {
                e.loading = None;
                taged_fill(e, info, addable);
            }
            Ok(Err(m)) => {
                e.loading = None;
                e.load_err = Some(m);
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => {
                e.loading = None;
                e.load_err = Some("the read stopped unexpectedly".into());
            }
        }
    }
    let mut res = None;
    if let Some(rx) = &e.save {
        match rx.try_recv() {
            Ok(r) => res = Some(r),
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => res = Some((TagDone { ok: 0, total: e.paths.len(), errs: vec!["the save stopped unexpectedly".into()] }, Vec::new())),
        }
    }
    if res.is_some() {
        e.save = None;
    }
    res
}

/// Writes the edit into the song(s) in a thread (tagedit.rs: temp copy + check, one song after the other).
fn taged_save(ctx: &egui::Context, e: &mut TagEd) {
    let edit = taged_edit(e);
    if edit.set.is_empty() {
        e.msg = Some("Nothing changed.".into());
        return;
    }
    // R348: after a partly failed save the songs that were written are not written again, while the typed edit is the same
    let sig = taged_sig(e);
    if sig != e.done_sig {
        e.done.clear();
    }
    e.done_sig = sig;
    let paths: Vec<std::path::PathBuf> = e.paths.iter().filter(|p| !e.done.contains(*p)).map(std::path::PathBuf::from).collect();
    if paths.is_empty() {
        e.msg = Some("Nothing left to save.".into());
        return;
    }
    let (tx, rx) = channel();
    let c2 = ctx.clone();
    std::thread::spawn(move || {
        let total = paths.len();
        let mut ok = 0;
        let mut errs = Vec::new();
        let mut written: Vec<String> = Vec::new();
        for (p, r) in crate::tagedit::write_many(&paths, &edit) {
            match r {
                Ok(()) => {
                    ok += 1;
                    written.push(p.to_string_lossy().into_owned());
                }
                Err(m) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    errs.push(if total == 1 { m } else { format!("{name}: {m}") });
                }
            }
        }
        let _ = tx.send((TagDone { ok, total, errs }, written));
        c2.request_repaint();
    });
    e.save = Some(rx);
    e.msg = None;
}
