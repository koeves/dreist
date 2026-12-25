//! Files from older versions, the slicer's next file and the file list's
//! scroll bars (Dreist #274, #278, #276).

use crate::tests::browser_list;
use crate::*;
use dreist_gui::app::{MouseKind, UiEvent};

fn editor() -> Option<Editor> {
    Editor::new(dreist_gui::skin::default_theme(), Model::new(project::new_document())).ok()
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dreist-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const OLD_PAD: &str =
    r#"<Pad name="PAD"><Layer name="Layer0" Ver="3.2" Envelope0Param0="0" Envelope0Param1="0.4" Envelope0Param2="0" Envelope0Param3="0.41" Envelope0Param4="0" Envelope1Param1="0.35" /></Pad>"#;

/// A kit, a pad and a project saved by an older version open with the
/// envelopes they were saved with.
#[test]
fn older_files_open_with_their_envelopes() {
    let Some(mut ed) = editor() else { return };
    let dir = folder("older-files");
    let env = |m: &Model| ["AmpEnvDecay", "AmpEnvSustain", "AmpEnvHold", "FreeEnvDecay"].map(|k| m.layer_node(0, 0, 0).and_then(|n| n.f32(k)));
    let want = [Some(0.4), Some(0.0), Some(0.41), Some(0.35)];
    let kit = dir.join("old.geistkit");
    std::fs::write(&kit, format!("<root>{}</root>", OLD_PAD.replace("PAD", "Pad0"))).unwrap();
    assert!(browser::load_kit_into_doc(&mut ed.model, &kit));
    assert_eq!(env(&ed.model), want, "kit");
    let song = dir.join("old.geist");
    std::fs::write(&song, format!(r#"<root version="3000"><Engine name="Engine0">{}</Engine></root>"#, OLD_PAD.replace("PAD", "Pad0"))).unwrap();
    let doc = app::read_project(&song).expect("project").0;
    assert_eq!(env(&Model::new(doc)), want, "project");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The next file in the slicer starts with its own slices: locked ones of
/// the file before do not stay.
#[test]
fn the_next_file_in_the_slicer_drops_the_locked_slices() {
    let Some(mut ed) = editor() else { return };
    let dir = folder("next-slices");
    let write = |name: &str, every: usize| {
        let v: Vec<f32> = (0..44100).map(|k| (k as f32 * 0.07).sin() * (-((k % every) as f32) / 600.0).exp()).collect();
        let f = dir.join(name);
        dreist_engine::write_wav(&f, 44100, &v, &v).unwrap();
        f
    };
    let (a, b) = (write("a.wav", 4000), write("b.wav", 9000));
    assert!(ed.slicer.start(&ed.model, &b));
    let want: Vec<u32> = ed.slicer.slices.iter().map(|s| s.start).collect();
    assert!(ed.slicer.start(&ed.model, &a));
    assert!(ed.slicer.slices.len() > 3);
    ed.slicer.slices.iter_mut().for_each(|s| s.locked = true);
    assert!(ed.slicer.start(&ed.model, &b));
    assert_eq!(ed.slicer.slices.iter().map(|s| s.start).collect::<Vec<_>>(), want);
    assert!(ed.slicer.slices.iter().all(|s| !s.locked));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A listing longer than the file list has a scroll bar that shows and
/// moves the position; a press on it picks and drags no file.
#[test]
fn the_file_list_scrolls_by_its_bar() {
    let Some(mut ed) = editor() else { return };
    let dir = folder("list-bar");
    for k in 0..200 {
        std::fs::write(dir.join(format!("{k:03}.wav")), b"").unwrap();
    }
    let Some(list) = browser_list(&mut ed, &dir) else { return };
    ed.sync();
    let r = ed.app.ctrl(&list).unwrap().rect;
    let (w, h) = (r.w as f32, r.h as f32);
    let at = ed.app.abs_rect(&list);
    let bar = |ed: &mut Editor, y: f32| {
        let p = ed.render_frame(1.0).clone();
        let px = |x: f32| p.pixel((at.x as f32 + x) as u32, (at.y as f32 + y) as u32).unwrap();
        // Beside the rows only the thumb differs from the empty edge.
        px(w - 5.0) != px(w - 0.5)
    };
    assert!(bar(&mut ed, 8.0) && !bar(&mut ed, h - 8.0), "the thumb at the top");
    let ev = |ed: &mut Editor, kind, y: f32| ed.handle(&UiEvent::Mouse { path: list.clone(), overload: "BrowserFileList".into(), kind, x: w - 5.0, y });
    ev(&mut ed, MouseKind::Down, 8.0);
    let b = ed.browser.as_ref().unwrap();
    assert!(b.selection().is_empty() && b.drag_items().is_empty(), "no file picked");
    ev(&mut ed, MouseKind::Drag, h);
    ev(&mut ed, MouseKind::Up, h);
    let rows = (h / browser::FILE_ROW) as usize;
    assert_eq!(ed.browser.as_ref().unwrap().selected_rows().1, 200 - rows, "the last row at the foot");
    assert!(bar(&mut ed, h - 8.0) && !bar(&mut ed, 8.0), "the thumb at the foot");
    // A short listing has none.
    let short = tests::preview_files("list-no-bar");
    ed.browser.as_mut().unwrap().browse(short.clone());
    ed.sync();
    assert!(!bar(&mut ed, 60.0));
    for d in [dir, short] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Dreist #305: the wheel stops with the last file at the foot of the
/// list, not at its top over empty space.
#[test]
fn the_wheel_stops_at_the_last_file() {
    let Some(mut ed) = editor() else { return };
    let dir = folder("list-wheel");
    for k in 0..60 {
        std::fs::write(dir.join(format!("{k:03}.wav")), b"").unwrap();
    }
    let Some(list) = browser_list(&mut ed, &dir) else { return };
    ed.sync();
    let h = ed.app.ctrl(&list).unwrap().rect.h as f32;
    let rows = (h / browser::FILE_ROW) as usize;
    for _ in 0..40 {
        ed.handle(&UiEvent::Wheel { path: list.clone(), overload: "BrowserFileList".into(), dy: -1.0, dx: 0.0 });
    }
    assert_eq!(ed.browser.as_ref().unwrap().selected_rows().1, 60 - rows, "the last row at the foot");
    ed.handle(&UiEvent::Wheel { path: list.clone(), overload: "BrowserFileList".into(), dy: 1.0, dx: 0.0 });
    assert_eq!(ed.browser.as_ref().unwrap().selected_rows().1, 60 - rows - 3, "one wheel step back up moves at once");
    let _ = std::fs::remove_dir_all(dir);
}

/// Dreist #282: a new project has no engines in its document yet; the pad
/// mode picked there stays.
#[test]
fn the_pad_mode_can_be_picked_in_a_new_project() {
    let Some(mut ed) = editor() else { return };
    let anchor = ed.app.root.path_of("PadMode").unwrap();
    for (i, want) in [(1, dreist_engine::live::PadMode::Chromatic), (2, dreist_engine::live::PadMode::Velocity)] {
        ed.handle(&UiEvent::MenuSelected { anchor: anchor.clone(), name: "PadMode".into(), index: i });
        assert_eq!(ed.model.pad_mode(ed.model.engine), want);
    }
}

/// Dreist #283: a press on the path opens that folder.
#[test]
fn the_path_opens_its_folders() {
    let Some(mut ed) = editor() else { return };
    let dir = folder("path-nav");
    let sub = dir.join("one/two");
    std::fs::create_dir_all(&sub).unwrap();
    dreist_engine::write_wav(&dir.join("one/here.wav"), 44100, &[0.0; 64], &[0.0; 64]).unwrap();
    ed.browser.as_mut().unwrap().browse(sub.clone());
    ed.sync();
    ed.render_frame(1.0);
    let nav = crate::slicer::by_overload(&ed.app.root, "BrowserPathNavigator").unwrap();
    let b = ed.browser.as_ref().unwrap();
    let x = (0..400).map(|x| x as f32).find(|&x| b.nav_button_at(x).is_some_and(|n| n.label == "one")).expect("the folder's button") + 3.0;
    for kind in [MouseKind::Down, MouseKind::Up] {
        ed.handle(&UiEvent::Mouse { path: nav.clone(), overload: "BrowserPathNavigator".into(), kind, x, y: 5.0 });
    }
    assert!(ed.browser.as_ref().unwrap().entry_paths().contains(&dir.join("one/here.wav")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dreist #285: the sixth layer mode is in the menu and stays picked.
#[test]
fn the_random_mode_without_repeats_can_be_picked() {
    let Some(mut ed) = editor() else { return };
    let combo = ed.app.root.path_of("SelModeCombo").unwrap();
    ed.handle(&UiEvent::Clicked { path: combo.clone(), name: "SelModeCombo".into(), id: 0, on: true });
    assert_eq!(ed.app.menu.as_ref().and_then(|m| m.items.get(5).cloned()).as_deref(), Some("Random (avoid previous)"));
    ed.handle(&UiEvent::MenuSelected { anchor: combo.clone(), name: "SelModeCombo".into(), index: 5 });
    ed.sync();
    assert_eq!(ed.app.ctrl(&combo).unwrap().text, "Random (avoid previous)");
}

/// Patterns picked and copied in a new project, as Dreist #282.
#[test]
fn patterns_can_be_picked_in_a_new_project() {
    let mut m = Model::new(project::new_document());
    pattern::set_current_pattern(&mut m.doc, 0, 3);
    assert_eq!(m.current_pattern(0), 3);
    let mut m = Model::new(project::new_document());
    assert_eq!(pattern::copy_to_next(&mut m, 0), Some(1));
    assert_eq!(m.current_pattern(0), 1);
}

/// Dreist #296: with the option on, Enter in the slicer presses Done.
#[test]
fn enter_closes_the_slicer_with_the_option_on() {
    let Some(mut ed) = editor() else { return };
    let dir = folder("enter-done");
    let v: Vec<f32> = (0..44100).map(|k| (k as f32 * 0.07).sin() * (-((k % 5000) as f32) / 600.0).exp()).collect();
    let f = dir.join("a.wav");
    dreist_engine::write_wav(&f, 44100, &v, &v).unwrap();
    let enter = UiEvent::Shortcut { key: "enter".into(), cmd: false, shift: false, alt: false, ctrl: false };
    for on in [false, true] {
        ed.modals.options.set(crate::modal::SLICER_ENTER_DONE, on);
        assert!(ed.slicer.start(&ed.model, &f));
        ed.handle(&enter);
        assert_eq!(ed.slicer.open, !on, "option {on}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
