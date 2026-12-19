//! The pattern view's automation and playhead, driven with the pointer on a
//! new document (no content needed): Graph Rec, the graph knobs, opened
//! MultiTrack lanes and per-track lengths.

use crate::Editor;
use crate::model::Model;
use dreist_gui::app::{MouseButton, UiEvent};

fn editor(w: i32, h: i32) -> Option<Editor> {
    let mut ed = Editor::new(dreist_gui::skin::default_theme(), Model::new(crate::project::new_document())).ok()?;
    ed.app.resize(w, h);
    ed.model.editor_tab = 0;
    ed.sync();
    Some(ed)
}

fn to(ed: &mut Editor, x: f32, y: f32) {
    for ev in ed.app.mouse_move(x, y) {
        ed.handle(&ev);
    }
}

fn press(ed: &mut Editor, path: &[usize]) -> (f32, f32) {
    let (x, y) = ed.app.origin(path);
    let r = ed.app.ctrl(path).unwrap().rect;
    let at = (x as f32 + r.w as f32 / 2.0, y as f32 + r.h as f32 / 2.0);
    to(ed, at.0, at.1);
    for ev in ed.app.mouse_down(MouseButton::Left) {
        ed.handle(&ev);
    }
    at
}

fn release(ed: &mut Editor) {
    for ev in ed.app.mouse_up(MouseButton::Left) {
        ed.handle(&ev);
    }
}

fn turn(ed: &mut Editor, path: &[usize], up: f32) {
    let (x, y) = press(ed, path);
    to(ed, x, y - up / 2.0);
    to(ed, x, y - up);
}

fn value(ed: &Editor, path: &[usize]) -> f32 {
    ed.app.ctrl(path).unwrap().value
}

/// Opens `track`'s automation with `lanes` in MultiTrack view.
fn open(ed: &mut Editor, track: usize, lanes: &[usize]) {
    let e = ed.model.engine;
    let p = ed.pattern.as_mut().unwrap();
    p.multi = true;
    p.auto_open.insert((e, track));
    p.auto_lanes.insert((e, track), lanes.to_vec());
    ed.sync();
}

/// The automation row of `track`'s lane `slot`.
fn lane_row(ed: &Editor, track: usize, slot: usize) -> Vec<usize> {
    let rows = ed.app.root.path_of("ControlsScrollView").unwrap();
    let (t, s) = (track.to_string(), slot.to_string());
    let i = ed.app.ctrl(&rows).unwrap().children.iter().position(|c| c.attr("autoTrack") == Some(&t) && c.attr("autoSlot") == Some(&s)).expect("the lane's row");
    [rows, vec![i]].concat()
}

fn in_row(ed: &Editor, row: &[usize], name: &str) -> Vec<usize> {
    [row.to_vec(), ed.app.ctrl(row).unwrap().path_of(name).unwrap()].concat()
}

fn velocities(ed: &Editor, track: usize) -> Vec<f32> {
    let e = ed.model.engine;
    ed.model.pattern(e, ed.model.current_pattern(e)).tracks[track].steps.iter().take(4).map(|s| s.lanes[0]).collect()
}

/// Dreist #266: Graph Rec starts at its middle, turns evenly with the
/// pointer and resets to the middle.
#[test]
fn graph_rec_starts_in_the_middle_and_turns_evenly() {
    let Some(mut ed) = editor(1400, 850) else { return };
    let knob = ed.app.root.path_of("InstoGraph").unwrap();
    assert_eq!(value(&ed, &knob), 0.5);
    let rec = ed.app.root.path_of("RecButton").unwrap();
    ed.app.ctrl_mut(&rec).unwrap().on = true;
    let (x, y) = press(&mut ed, &knob);
    for i in 1..=40u32 {
        // Recording: each move writes the step under the playhead.
        ed.set_playback(true, [Some(i / 4 % 16); 8], None);
        to(&mut ed, x, y - i as f32);
        let want = 0.5 + i as f32 / 200.0;
        assert!((value(&ed, &knob) - want).abs() < 1e-3, "{} px: {}", i, value(&ed, &knob));
        let (e, t) = (ed.model.engine, ed.model.pad[ed.model.engine]);
        let st = ed.model.pattern(e, ed.model.current_pattern(e)).tracks[t].steps[(i / 4 % 16) as usize].lanes[ed.model.pattern_view[e].lane];
        assert!((st - want).abs() < 1e-3, "step {} took {st}, the knob shows {want}", i / 4);
    }
    release(&mut ed);
    assert!((value(&ed, &knob) - 0.7).abs() < 1e-3, "it stays where it was left");
    assert_eq!(ed.pattern.as_ref().unwrap().reset_value(&knob, "InstoGraph"), Some(0.5));
}

/// Dreist #268: in every view the graph knobs start at 0, move the lane by
/// no more than they are turned, go back when let go, and start again from
/// the lane as it is; Variance shows the track's amount.
#[test]
fn graph_knobs_start_and_rest_in_the_middle() {
    for multi in [false, true] {
        let Some(mut ed) = editor(1400, 850) else { return };
        let e = ed.model.engine;
        let t = ed.model.visible_pads().0 + 15;
        ed.model.pad[e] = t;
        ed.model.pattern_view[e].lane = 0;
        ed.pattern.as_mut().unwrap().multi = multi;
        ed.sync();
        let row = if multi {
            open(&mut ed, t, &[0]);
            lane_row(&ed, t, 0)
        } else {
            ed.app.root.path_of("SingleAutoControl").unwrap()
        };
        for n in ["ScaleKnob", "CompKnob", "RandKnob", "VarianceKnob"] {
            assert_eq!(value(&ed, &in_row(&ed, &row, n)), 0.5, "{n}, MultiTrack {multi}");
        }
        let before = velocities(&ed, t);
        let knob = in_row(&ed, &row, "ScaleKnob");
        // 10 px down: 0.45, every step 0.1 lower, twice.
        for k in 1..=2 {
            turn(&mut ed, &knob, -10.0);
            assert!((value(&ed, &knob) - 0.45).abs() < 1e-3, "held: {}", value(&ed, &knob));
            release(&mut ed);
            assert_eq!(value(&ed, &knob), 0.5, "let go, MultiTrack {multi}");
            // A press elsewhere: the next turn is no double click.
            let comp = in_row(&ed, &row, "CompKnob");
            press(&mut ed, &comp);
            release(&mut ed);
            for (a, b) in velocities(&ed, t).iter().zip(&before) {
                assert!((b - a - 0.1 * k as f32).abs() < 2e-3, "turn {k}: {b} to {a}");
            }
        }
        let var = in_row(&ed, &row, "VarianceKnob");
        turn(&mut ed, &var, 20.0);
        release(&mut ed);
        ed.sync();
        assert!((value(&ed, &var) - 0.6).abs() < 1e-3, "Variance keeps its amount: {}", value(&ed, &var));
    }
}

/// Dreist #268: a graph knob used on one track, then on another, changes
/// the second from its own values.
#[test]
fn graph_knobs_start_from_each_tracks_own_lane() {
    let Some(mut ed) = editor(1400, 850) else { return };
    let top = ed.model.visible_pads().0 + 15;
    open(&mut ed, top, &[0]);
    open(&mut ed, top - 1, &[0]);
    let a = in_row(&ed, &lane_row(&ed, top, 0), "ScaleKnob");
    turn(&mut ed, &a, -60.0);
    release(&mut ed);
    let before = velocities(&ed, top - 1);
    let b = in_row(&ed, &lane_row(&ed, top - 1, 0), "ScaleKnob");
    turn(&mut ed, &b, -10.0);
    release(&mut ed);
    for (now, was) in velocities(&ed, top - 1).iter().zip(&before) {
        assert!((was - now - 0.1).abs() < 2e-3, "{was} to {now}");
    }
}

/// Dreist #269: with any tracks and lanes open the rows fill the view to
/// its bottom at every scroll position, every row can be scrolled into
/// view, and the controls line up with the grid.
#[test]
fn opened_lanes_fill_the_view_at_every_scroll_position() {
    for (w, h) in [(1150, 700), (1400, 850), (1900, 1100)] {
        for opened in [vec![], vec![(15, 1)], vec![(0, 1)], vec![(15, 3), (7, 1)], vec![(15, 9), (8, 2), (1, 4), (0, 1)]] {
            let Some(mut ed) = editor(w, h) else { return };
            let (e, first) = (ed.model.engine, ed.model.visible_pads().0);
            ed.pattern.as_mut().unwrap().multi = true;
            ed.sync();
            for &(t, n) in &opened {
                open(&mut ed, first + t, &(0..n).collect::<Vec<_>>());
            }
            let grid = ed.app.root.path_of("PatternGrid").unwrap();
            let rows = ed.app.root.path_of("ControlsScrollView").unwrap();
            let gh = ed.app.ctrl(&grid).unwrap().rect.h;
            let lanes: usize = opened.iter().map(|o| o.1).sum();
            let mut seen = std::collections::BTreeSet::new();
            ed.model.pattern_view[e].v_px = 0;
            loop {
                ed.sync();
                let lay = ed.pattern.as_ref().unwrap().layout(&ed.app, &ed.model).unwrap();
                let end = (0..lay.tracks).map(|r| lay.row_y(r) + lay.row_h).chain(lay.graphs.iter().map(|g| g.y + g.h)).fold(0.0, f32::max);
                let what = format!("{w}x{h}, open {opened:?}, scrolled {:?}", lay.scroll);
                assert!(lay.scroll.1 == 0 || end >= gh as f32, "{what}: rows end at {end} of {gh}");
                assert!(lay.row_y(0) <= 0.0, "{what}: the rows start at the top");
                for r in 0..lay.tracks {
                    if lay.row_y(r) >= 0.0 && lay.row_y(r) + lay.row_h <= gh as f32 {
                        seen.insert((lay.track(r), usize::MAX));
                    }
                }
                seen.extend(lay.graphs.iter().filter(|g| g.y >= 0.0 && g.y + g.h <= gh as f32).map(|g| (g.track, g.slot)));
                // The controls beside the grid.
                let ys: Vec<i32> = ed.app.ctrl(&rows).unwrap().children.iter().map(|c| c.rect.y).collect();
                let want: Vec<i32> = (0..lay.tracks).map(|r| lay.row_y(r) as i32).chain(lay.graphs.iter().map(|g| g.y as i32)).collect();
                assert_eq!(ys, want, "{what}");
                if lay.scroll.0 >= lay.scroll.1 {
                    break;
                }
                let before = lay.scroll.0;
                ed.handle(&UiEvent::Wheel { path: grid.clone(), overload: "PatternGrid".into(), dy: -1.0, dx: 0.0 });
                assert!(ed.model.pattern_view[e].v_px > before, "{what}: the wheel scrolls on");
            }
            assert_eq!(seen.len(), 16 + lanes, "{w}x{h}, open {opened:?}: every row was in view");
        }
    }
}

/// Dreist #267: each row's playhead is its track's own, also when the
/// pattern wraps and a shorter track does not.
#[test]
fn each_track_shows_its_own_playhead() {
    let Some(mut ed) = editor(1400, 850) else { return };
    let e = ed.model.engine;
    let t = ed.model.visible_pads().0 + 15;
    let cur = ed.model.current_pattern(e);
    ed.model.engine_mut(e).child_mut_or_insert("StepPattern", &format!("StepPattern{cur}")).child_mut_or_insert("Track", &format!("Track{t}")).set("TrackLength", 5);
    ed.sync();
    assert_eq!(ed.model.pattern(e, cur).tracks[t].length, 5);
    let grid = ed.app.root.path_of("PatternGrid").unwrap();
    let (gx, gy) = ed.app.origin(&grid);
    let lay = ed.pattern.as_ref().unwrap().layout(&ed.app, &ed.model).unwrap();
    let cell = |row: usize, st: usize| ((gx as f32 + lay.step_x(st) + lay.step_w / 2.0) as u32, (gy as f32 + lay.row_y(row) + lay.row_h / 2.0) as u32);
    let (other, own) = (lay.row_of(t - 2), lay.row_of(t));
    let shot = |ed: &mut Editor, at: Option<(u32, u32)>| {
        let mut tracks = [[at.map_or(0, |a| a.0); 64]; 8];
        tracks[e][t] = at.map_or(0, |a| a.1);
        ed.set_playback_at(at.is_some(), [at.map(|a| a.0); 8], &tracks, None);
        ed.render_frame(1.0).clone()
    };
    let px = |p: &dreist_gui::tiny_skia::Pixmap, (x, y): (u32, u32)| p.pixel(x, y).unwrap();
    for abs in [3, 4, 5, 15, 16, 17, 21, 33] {
        // A frame with the playheads elsewhere, then the one looked at.
        let away = shot(&mut ed, Some(((abs + 8) % 16, (abs + 2) % 5)));
        let p = shot(&mut ed, Some((abs % 16, abs % 5)));
        let lit = |row: usize| (0..16).filter(|&st| px(&p, cell(row, st)) != px(&away, cell(row, st))).collect::<Vec<_>>();
        let pair = |a: u32, b: u32| {
            let mut v = vec![a as usize, b as usize];
            v.sort_unstable();
            v
        };
        assert_eq!(lit(own), pair(abs % 5, (abs + 2) % 5), "step {abs}: the short track");
        assert_eq!(lit(other), pair(abs % 16, (abs + 8) % 16), "step {abs}: a full track");
    }
}

/// Dreist #270: the source strip spans the window at every width, its
/// buttons alike wide, with the macros at the right edge.
#[test]
fn the_source_strip_widens_with_the_window() {
    let mut last = 0;
    for w in [1150, 1400, 1578, 2200] {
        let Some(mut ed) = editor(w, 850) else { return };
        let _ = ed.render(1.0);
        let rect = |n: &str| {
            let p = ed.app.root.path_of(n).unwrap();
            let (x, _) = ed.app.origin(&p);
            (x, ed.app.ctrl(&p).unwrap().rect.w)
        };
        let (bar_x, bar_w) = rect("TransmodSelectPanel");
        let src: Vec<_> = (1..=28).map(|i| rect(&format!("Src{i}"))).collect();
        assert!(src.iter().all(|s| s.1 == src[0].1), "alike wide at {w}");
        assert!(src[0].1 > last, "wider buttons at {w}: {}", src[0].1);
        last = src[0].1;
        assert_eq!((0..28).map(|i| rect(&format!("FlashSrc{}", i + 1))).collect::<Vec<_>>(), src, "the flashes follow at {w}");
        // Less than a pixel a button is left over before the macros.
        let macro0 = rect("Macro0").0 - 13;
        let gap = macro0 - (src[27].0 + src[27].1);
        assert!((0..28).contains(&gap), "{gap} px before the macros at {w}");
        let end = rect("Macro3");
        assert_eq!(end.0 + end.1 + 13, bar_x + bar_w, "the last macro ends the strip at {w}");
    }
}

/// Opening a track or adding a lane scrolls just enough to show the track
/// with its graphs, the bottom track's too.
#[test]
fn opening_automation_scrolls_to_it() {
    let Some(mut ed) = editor(1400, 850) else { return };
    let (e, first) = (ed.model.engine, ed.model.visible_pads().0);
    ed.pattern.as_mut().unwrap().multi = true;
    ed.sync();
    let rows = ed.app.root.path_of("ControlsScrollView").unwrap();
    let click = |ed: &mut Editor, row: Vec<usize>, name: &str| {
        let path = in_row(ed, &row, name);
        ed.handle(&UiEvent::Clicked { path, name: name.into(), id: 0, on: true });
        ed.sync();
        let lay = ed.pattern.as_ref().unwrap().layout(&ed.app, &ed.model).unwrap();
        let grid = ed.app.root.path_of("PatternGrid").unwrap();
        let h = ed.app.ctrl(&grid).unwrap().rect.h as f32;
        assert!(lay.row_y(lay.row_of(first)) >= 0.0, "{name}: the track is in view");
        assert!(lay.graphs.iter().filter(|g| g.track == first).all(|g| g.y + g.h <= h), "{name}: its graphs are in view");
        lay.graphs.iter().filter(|g| g.track == first).count()
    };
    let i = ed.app.ctrl(&rows).unwrap().children.iter().position(|c| c.attr("track") == Some(&first.to_string())).unwrap();
    assert_eq!(ed.model.pattern_view[e].v_px, 0);
    assert_eq!(click(&mut ed, [rows, vec![i]].concat(), "AutomateButton"), 1);
    let row = lane_row(&ed, first, 0);
    assert_eq!(click(&mut ed, row, "AddButton"), 2);
}

/// The graph knobs mark the value they are at, also at their middle, where
/// a centred knob has no arc.
#[test]
fn graph_knobs_mark_their_value_at_rest() {
    let Some(mut ed) = editor(1400, 850) else { return };
    let (e, t) = (ed.model.engine, ed.model.visible_pads().0 + 15);
    open(&mut ed, t, &[0]);
    let row = lane_row(&ed, t, 0);
    let marked = |ed: &mut Editor, name: &str, value: f32| {
        let (x, y) = ed.app.origin(&in_row(ed, &row, name));
        let p = ed.render_frame(1.0).clone();
        // On the ring at the value's angle, and at the ring's far side.
        let at = |v: f32| {
            let a = (110.0 + v * 320.0f32).to_radians();
            p.pixel((x as f32 + 10.0 + a.cos() * 7.0) as u32, (y as f32 + 10.0 + a.sin() * 7.0) as u32).unwrap()
        };
        at(value) != at(if value > 0.5 { 0.2 } else { 0.8 })
    };
    for name in ["ScaleKnob", "CompKnob", "RandKnob", "VarianceKnob"] {
        assert!(marked(&mut ed, name, 0.5), "{name} at rest");
    }
    let cur = ed.model.current_pattern(e);
    assert_eq!(ed.model.pattern(e, cur).tracks[t].rand[0], 0.5);
    let knob = in_row(&ed, &row, "VarianceKnob");
    turn(&mut ed, &knob, 60.0);
    release(&mut ed);
    ed.sync();
    assert!(marked(&mut ed, "VarianceKnob", 0.8), "Variance at its amount");
}
