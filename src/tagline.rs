// Tag line / tag flow drawing of a song row. Split out of widgets.rs in v1.9zza, no change (same module scope via `include!`).
/// Row of a song (title / artist).
/// Second line of a song row, like the HTML.
/// HTML artistParts / genreParts: names are separated by ";" or " / ".
fn tag_parts(s: &str) -> Vec<&str> {
    s.split(';').flat_map(|x| x.split(" / ")).map(|x| x.trim()).filter(|x| !x.is_empty()).collect()
}

/// HTML setSub: "Artist, Artist \u{b7} Album", every name is a link (hover: white + underline, tooltip) that opens its page.
/// Returns the clicked (tab, name). Call it after the other widgets of the area so the links get the click.
fn tag_line(ui: &egui::Ui, id: &str, song: &Song, pos: egui::Pos2, font: egui::FontId, ink: egui::Color32, clip: egui::Rect, ell: bool) -> Option<(Tab, String)> {
    let mut segs: Vec<(String, Option<(Tab, String)>)> = vec![];
    let ar = tag_parts(&song.artist);
    if ar.is_empty() {
        segs.push(("Unknown artist".to_string(), None));
    }
    for (i, n) in ar.iter().enumerate() {
        if i > 0 {
            segs.push((", ".to_string(), None));
        }
        segs.push((n.to_string(), Some((Tab::Artists, n.to_string()))));
    }
    if !song.album.is_empty() {
        segs.push((" \u{b7} ".to_string(), None));
        segs.push((song.album.clone(), Some((Tab::Albums, song.album.clone()))));
    }
    let mut x = pos.x;
    let mut out = None;
    let p = ui.painter().with_clip_rect(clip);
    for (i, (text, link)) in segs.into_iter().enumerate() {
        let g0 = p.layout_no_wrap(text.clone(), font.clone(), ink);
        let (mut w, h) = (g0.size().x, g0.size().y);
        // HTML #ms: nowrap + text-overflow:ellipsis (the player bar); the Now Playing line is only clipped
        let mut cut = false;
        if ell && x + w > clip.right() + 0.5 {
            if clip.right() - x < 6.0 {
                break;
            }
            w = lay_ell(&p, &text, &font, ink, clip.right() - x).size().x;
            cut = true;
        }
        let rect = egui::Rect::from_min_size(egui::pos2(x, pos.y - h / 2.0), egui::vec2(w, h));
        let mut col = ink;
        let mut under = false;
        if let Some((t, name)) = link {
            let hit = rect.intersect(clip);
            if hit.is_positive() {
                let r = ui.interact(hit, ui.id().with((id, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if r.hovered() {
                    col = egui::Color32::WHITE;
                    under = true;
                }
                if r.clicked() {
                    out = Some((t, name.clone()));
                }
                let _ = r.tip_with(|| format!("{}: {}", if t == Tab::Artists { "Artist" } else { "Album" }, name));
            }
        }
        let g = if cut { lay_ell(&p, &text, &font, col, clip.right() - x) } else { p.layout_no_wrap(text, font.clone(), col) };
        p.galley(rect.min, g, col);
        if under {
            p.line_segment([egui::pos2(rect.left(), rect.bottom() - 1.0), egui::pos2(rect.right(), rect.bottom() - 1.0)], egui::Stroke::new(1.0, col));
        }
        x += w;
        if cut {
            break;
        }
    }
    out
}

/// One word (or part of one) of the wrapped artist / album line of Now Playing.
struct TagPiece {
    text: String,
    seg: usize,
    x: f32,
    line: usize,
    w: f32,  // advance width (with a trailing space)
    tw: f32, // width without the trailing space (hit area, underline)
    link: Option<(Tab, String)>,
}

/// Now Playing artist / album line, wrapped at width `w` like the title (words; an over-long word breaks anywhere).
/// Returns the pieces, the line pitch and the height of the lines after the first.
fn tag_flow(p: &egui::Painter, song: &Song, font: &egui::FontId, w: f32) -> (Vec<TagPiece>, f32, f32) {
    let mut segs: Vec<(String, Option<(Tab, String)>)> = vec![];
    let ar = tag_parts(&song.artist);
    if ar.is_empty() {
        segs.push(("Unknown artist".to_string(), None));
    }
    for (i, n) in ar.iter().enumerate() {
        if i > 0 {
            segs.push((", ".to_string(), None));
        }
        segs.push((n.to_string(), Some((Tab::Artists, n.to_string()))));
    }
    if !song.album.is_empty() {
        segs.push((" \u{b7} ".to_string(), None));
        segs.push((song.album.clone(), Some((Tab::Albums, song.album.clone()))));
    }
    let w = w.max(40.0);
    let pitch = p.layout_no_wrap("Ag".to_string(), font.clone(), egui::Color32::WHITE).size().y;
    let meas = |t: &str| p.layout_no_wrap(t.to_string(), font.clone(), egui::Color32::WHITE).size().x;
    let (mut x, mut line) = (0.0f32, 0usize);
    let mut out: Vec<TagPiece> = vec![];
    for (si, (text, link)) in segs.into_iter().enumerate() {
        for word in text.split_inclusive(' ') {
            let mut word = word.to_string();
            loop {
                if x == 0.0 {
                    word = word.trim_start_matches(' ').to_string();
                }
                if word.is_empty() {
                    break;
                }
                let tw = meas(word.trim_end_matches(' '));
                if x + tw > w + 0.5 && x > 0.0 {
                    x = 0.0;
                    line += 1;
                    continue;
                }
                if tw > w + 0.5 && word.chars().count() > 1 {
                    // longer than a whole line: cut after the last character that fits (binary search, at least one)
                    let ends: Vec<usize> = word.char_indices().map(|(i, _)| i).collect(); // ends[k] = bytes of the first k chars
                    let (mut k, mut hi) = (1, ends.len() - 1);
                    while k < hi {
                        let mid = (k + hi + 1) / 2;
                        if meas(&word[..ends[mid]]) <= w {
                            k = mid;
                        } else {
                            hi = mid - 1;
                        }
                    }
                    let head = word[..ends[k]].to_string();
                    let tail = word[ends[k]..].to_string();
                    let hw = meas(&head);
                    out.push(TagPiece { text: head, seg: si, x, line, w: hw, tw: hw, link: link.clone() });
                    x = 0.0;
                    line += 1;
                    word = tail;
                    continue;
                }
                let aw = meas(&word);
                out.push(TagPiece { text: word, seg: si, x, line, w: aw, tw, link: link.clone() });
                x += aw;
                break;
            }
        }
    }
    (out, pitch, pitch * line as f32)
}

/// Draws the wrapped line: `origin` = left edge and vertical centre of the first line. Returns the clicked (tab, name).
fn tag_flow_draw(ui: &egui::Ui, id: &str, pieces: &[TagPiece], pitch: f32, origin: egui::Pos2, font: &egui::FontId, ink: egui::Color32, clip: egui::Rect) -> Option<(Tab, String)> {
    let p = ui.painter().with_clip_rect(clip);
    let pu = ui.painter().with_clip_rect(clip.expand2(egui::vec2(0.0, 3.0))); // underline of the last line sits on the clip edge
    let rect_of = |t: &TagPiece, wid: f32| egui::Rect::from_min_size(egui::pos2(origin.x + t.x, origin.y - pitch / 2.0 + pitch * t.line as f32), egui::vec2(wid, pitch));
    // underline / hit width: up to the next word when it is on the same line and in the same link (no gaps between words)
    let span = |i: usize| -> f32 {
        let t = &pieces[i];
        match pieces.get(i + 1) {
            Some(n) if n.seg == t.seg && n.line == t.line => (n.x - t.x).max(t.tw),
            _ => t.tw,
        }
    };
    let mut hot: Option<usize> = None;
    let mut out = None;
    for (i, t) in pieces.iter().enumerate() {
        let Some((tab, name)) = &t.link else { continue };
        let hit = rect_of(t, span(i)).intersect(clip);
        if !hit.is_positive() {
            continue;
        }
        let r = ui.interact(hit, ui.id().with((id, i)), egui::Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.hovered() {
            hot = Some(t.seg);
        }
        if r.clicked() {
            out = Some((*tab, name.clone()));
        }
        let _ = r.tip_with(|| format!("{}: {}", if *tab == Tab::Artists { "Artist" } else { "Album" }, name));
    }
    for (i, t) in pieces.iter().enumerate() {
        let on = hot == Some(t.seg);
        let col = if on { egui::Color32::WHITE } else { ink };
        let r = rect_of(t, t.w);
        p.galley(r.min, p.layout_no_wrap(t.text.clone(), font.clone(), col), col);
        if on {
            let y = (r.bottom() - 1.5).round() + 0.5;
            pu.line_segment([egui::pos2(r.left(), y), egui::pos2(r.left() + span(i), y)], egui::Stroke::new(1.0, col));
        }
    }
    out
}
