// Drag the window from anywhere (user, 2026-12-06; included in app.rs). A left press that no widget takes (no slider, scrollbar, splitter,
// text box, dialog or queue grip under it) and that then moves 10 px starts a native window move. In the small (phone) layout the window
// just moves. In the wide layout it first becomes phone size (phone_size), centred on the pointer, then the move goes on.
const WD_EDGE: f32 = 6.0; // the resize edges keep their own handling
const WD_MOVE: f32 = 10.0; // egui decides "dragging a widget" after ~6 px; stay beyond that so a widget always wins

impl App {
    fn window_drag_anywhere(&mut self, ctx: &egui::Context) {
        let (pressed, down, pos, latest, maxed, full, inner) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
                i.pointer.latest_pos(),
                i.viewport().maximized.unwrap_or(false),
                i.viewport().fullscreen.unwrap_or(false),
                i.viewport().inner_rect,
            )
        });
        // a started phone-size switch: un-maximise, resize + place, then hand over to the system move
        if self.wd_stage > 0 {
            if !down {
                self.wd_stage = 0;
                return;
            }
            ctx.request_repaint();
            // the pointer keeps moving while the window un-maximises: follow it, so the system move starts with the pointer
            // on the same relative spot (a stale target left the pointer outside the window)
            if let Some(c) = cursor_points(ctx) {
                self.wd_to = c - self.wd_rel;
            }
            if self.wd_stage == 1 {
                if !maxed || self.wd_frames > 30 {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(crate::phone_size(ctx)));
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(self.wd_to));
                    self.wd_stage = 2;
                    self.wd_frames = 0;
                } else {
                    self.wd_frames += 1;
                }
            } else {
                self.wd_frames += 1;
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(self.wd_to));
                if self.wd_frames >= 3 {
                    start_drag(ctx);
                    self.wd_stage = 0;
                }
            }
            return;
        }
        if pressed {
            self.wd_cand = None;
            if let Some(p) = pos {
                let r = ctx.content_rect();
                let inside = p.x > r.left() + WD_EDGE && p.x < r.right() - WD_EDGE && p.y > r.top() + WD_EDGE && p.y < r.bottom() - WD_EDGE;
                // only the plain background layer: menus, dialogs and panels float above it
                let bg = ctx.layer_id_at(p).is_none_or(|l| l.order == egui::Order::Background);
                let free = !egui::Popup::is_any_open(ctx) && self.lyp.is_none() && self.lyed.is_none() && self.ly_ask.is_none() && !self.help_open;
                if inside && bg && free && !full && p.y >= TITLE_DRAG_H {
                    self.wd_cand = Some(p);
                }
            }
        }
        if !down {
            self.wd_cand = None;
            return;
        }
        let (Some(p0), Some(now)) = (self.wd_cand, latest) else { return };
        if (now - p0).length() < WD_MOVE {
            return;
        }
        self.wd_cand = None;
        if ctx.dragged_id().is_some() || ctx.egui_is_using_pointer() {
            return; // a widget has the drag
        }
        if self.is_phone {
            start_drag(ctx);
            return;
        }
        // wide layout -> phone size, window centred on the pointer (kept inside the old window area)
        let ps = crate::phone_size(ctx);
        self.wd_to = match inner {
            Some(ir) => {
                let cur = ir.min + now.to_vec2();
                let x = (cur.x - ps.x / 2.0).clamp(ir.min.x, (ir.max.x - ps.x).max(ir.min.x));
                let y = (cur.y - ps.y / 2.0).clamp(ir.min.y, (ir.max.y - ps.y).max(ir.min.y));
                self.wd_rel = egui::vec2(cur.x - x, cur.y - y);
                egui::pos2(x, y)
            }
            None => {
                self.wd_rel = ps / 2.0;
                egui::Pos2::ZERO
            }
        };
        if maxed {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        }
        egui_winit::end_move(); // the un-maximise + OuterPosition frames must not wait for an earlier move's skip hold
        self.wd_stage = 1;
        self.wd_frames = 0;
        ctx.request_repaint();
    }
}
