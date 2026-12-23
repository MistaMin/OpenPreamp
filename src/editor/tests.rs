use super::*;
use openplugin::dri::goodlookindri::scene::{Cmd, Rect};
use std::cell::RefCell;
use std::io::Write;

fn editor() -> (OpenPreampEditor, Arc<Shared>) {
    let mut ed = OpenPreampEditor::new(EditorHost::detached());
    let shared = Arc::new(Shared::default());
    ed.bind(Some(shared.clone() as EditorState));
    (ed, shared)
}

/// An editor on a host that keeps every gesture it is sent.
fn recording() -> (OpenPreampEditor, Rc<RefCell<Vec<Gesture>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    (OpenPreampEditor::new(EditorHost::new(move |g| sink.borrow_mut().push(g))), seen)
}

fn click(ed: &mut OpenPreampEditor, x: f32, y: f32) {
    let k = ed.k();
    ed.mouse_down(x * k, y * k, 1);
    ed.mouse_up(x * k, y * k);
}

fn drag(ed: &mut OpenPreampEditor, (_, cx, cy, _): (usize, f32, f32, f32), up: f32) {
    let k = ed.k();
    ed.mouse_down(cx * k, cy * k, 1);
    ed.mouse_move(cx * k, (cy - up * 0.5) * k);
    ed.mouse_move(cx * k, (cy - up) * k);
    ed.mouse_up(cx * k, (cy - up) * k);
}

/// The middle of a bank's key, in layout units.
fn key_of(param: usize, key: usize) -> (f32, f32) {
    let bank = BANKS.iter().find(|b| b.param == param).expect("a bank for the parameter");
    let [x, y, w, h] = bank.key_rects(1.0).nth(key).expect("the key");
    (x + w * 0.5, y + h * 0.5)
}

fn middle([x, y, w, h]: [f32; 4]) -> (f32, f32) {
    (x + w * 0.5, y + h * 0.5)
}

/// Clicks the key in the left meter panel that opens (or closes) the meter menu.
fn meter_key(ed: &mut OpenPreampEditor) {
    let (x, y) = middle(OPENERS[0]);
    click(ed, x, y);
}

#[test]
fn every_parameter_has_a_control() {
    // The engine button stands for Modeled and the engine's choice (and reaches Off through the model).
    let shown: Vec<usize> = KNOBS.iter().map(|k| k.0).chain(TOGGLES.iter().map(|t| t.0)).chain(BANKS.iter().map(|b| b.param)).chain([idx::CIRCUIT, idx::ENGINE]).collect();
    for (i, info) in PARAMS.iter().enumerate() {
        // `hqMode` is 1.3.0's switch from before `preampOversampling`; it had no control there either.
        assert_eq!(shown.contains(&i), i != idx::HQ, "{}", info.id);
    }
    for bank in &BANKS {
        let mut values: Vec<usize> = bank.keys.iter().map(|key| key.1 as usize).collect();
        values.sort_unstable();
        // Oversampling's Legacy choice is for old sessions: the keys show the factor it gives.
        let first = usize::from(bank.param == idx::OVERSAMPLING);
        assert_eq!(values, (first..PARAMS[bank.param].choices.len()).collect::<Vec<_>>(), "{}", PARAMS[bank.param].id);
    }
}

#[test]
fn a_key_sets_its_choice_and_a_toggle_flips() {
    let (mut ed, seen) = recording();
    let (_, [x, y, w, h], _) = TOGGLES[0];
    click(&mut ed, x + w * 0.5, y + h * 0.5);
    assert_eq!(*seen.borrow(), [Gesture::Begin(idx::MS as u32), Gesture::Perform(idx::MS as u32, 1.0), Gesture::End(idx::MS as u32)]);

    // The gap between two keys presses neither.
    seen.borrow_mut().clear();
    let [x, y, w, h] = BANKS[7].key_rects(1.0).next().expect("the first key");
    click(&mut ed, x + w + 1.5, y + h * 0.5);
    assert!(seen.borrow().is_empty() && BANKS[7].param == idx::OVERSAMPLING, "{:?}", seen.borrow());

    // The clicked row has the keyboard: an arrow moves one key along it. A screen reader finds
    // every control on show by its parameter's name and value.
    let (x, y) = key_of(idx::OVERSAMPLING, 0);
    click(&mut ed, x, y);
    seen.borrow_mut().clear();
    ed.key_down(Key::Right, Modifiers::NONE);
    ed.key_up(Key::Right, Modifiers::NONE);
    assert!(seen.borrow().contains(&Gesture::Perform(idx::OVERSAMPLING as u32, 2.0)), "{:?}", seen.borrow());
    let nodes = ed.accessibility_nodes();
    assert_eq!(nodes.len(), KNOBS.len() + TOGGLES.len() - 1 + 5 + 1 + OPENERS.len(), "the menu's four controls are not on show");
    assert!(nodes.iter().any(|n| n.label == "Preamp Oversampling" && n.value == "2x" && n.focused), "{nodes:?}");
    assert!(nodes.iter().any(|n| n.label == "Engine" && n.value == "HQ"), "{nodes:?}");
}

#[test]
fn model_and_pad_step_through_their_choices() {
    let (mut ed, seen) = recording();
    let values = |seen: &Rc<RefCell<Vec<Gesture>>>| seen.borrow().iter().filter_map(|g| if let Gesture::Perform(_, v) = g { Some(*v) } else { None }).collect::<Vec<_>>();
    // 1.3.0's order: Off, Brit, N-Type, FSF, A-Type, and round again. A new instance is on N-Type.
    let (x, y) = middle(BANKS[5].rect);
    for _ in 0..5 {
        click(&mut ed, x, y);
        ed.damage();
    }
    assert_eq!(values(&seen), [2.0, 4.0, 3.0, 0.0, 1.0]);
    seen.borrow_mut().clear();
    ed.modifiers_changed(Modifiers { shift: true, ..Modifiers::NONE });
    click(&mut ed, x, y);
    ed.damage();
    ed.modifiers_changed(Modifiers::NONE);
    assert_eq!(values(&seen), [0.0], "Shift-click steps back");
    seen.borrow_mut().clear();
    let (x, y) = middle(BANKS[6].rect);
    for _ in 0..3 {
        click(&mut ed, x, y);
        ed.damage();
    }
    assert_eq!(values(&seen), [2.0, 0.0, 1.0], "Unity, then +10, -20 and Unity again");
    assert!(seen.borrow().iter().all(|g| matches!(g, Gesture::Begin(1) | Gesture::Perform(1, _) | Gesture::End(1))));
}

/// One button for Modeled, the engine and Off: Off, Standard, Circuit, HQ and round again.
#[test]
fn one_button_steps_the_engine() {
    let (mut ed, seen) = recording();
    let (x, y) = middle(ENGINE_BUTTON);
    let performed = |seen: &Rc<RefCell<Vec<Gesture>>>| seen.borrow_mut().drain(..).filter_map(|g| if let Gesture::Perform(i, v) = g { Some((i as usize, v)) } else { None }).collect::<Vec<_>>();
    ed.param_changed(idx::TYPE, 0.0);
    assert_eq!(ENGINES[ed.ui.engine], "HQ", "a new instance is modeled, on HQ");
    // Each click moves only the parameters that have to change.
    click(&mut ed, x, y);
    assert_eq!((performed(&seen), ENGINES[ed.ui.engine]), (vec![(idx::TYPE, 3.0)], "Off"));
    click(&mut ed, x, y);
    assert_eq!((performed(&seen), ENGINES[ed.ui.engine]), (vec![(idx::CIRCUIT, 0.0), (idx::TYPE, 0.0)], "Standard"), "the model that ran last comes back");
    click(&mut ed, x, y);
    assert_eq!((performed(&seen), ENGINES[ed.ui.engine]), (vec![(idx::CIRCUIT, 1.0), (idx::ENGINE, 1.0)], "Circuit"));
    click(&mut ed, x, y);
    assert_eq!((performed(&seen), ENGINES[ed.ui.engine]), (vec![(idx::ENGINE, 0.0)], "HQ"));
    // Shift-click and the left arrow step back; the right arrow and Return step on.
    ed.modifiers_changed(Modifiers { shift: true, ..Modifiers::NONE });
    click(&mut ed, x, y);
    ed.modifiers_changed(Modifiers::NONE);
    assert_eq!(ENGINES[ed.ui.engine], "Circuit");
    assert!(ed.key_down(Key::Left, Modifiers::NONE) && ENGINES[ed.ui.engine] == "Standard");
    assert!(ed.key_down(Key::Return, Modifiers::NONE) && ed.key_down(Key::Right, Modifiers::NONE) && ENGINES[ed.ui.engine] == "HQ");
    // The model's own Off shows here too, and the status line follows.
    ed.param_changed(idx::TYPE, 3.0);
    assert_eq!((ENGINES[ed.ui.engine], ed.ui.engine_name()), ("Off", "Off"));
    // A screen reader steps it and sets it like any other control.
    let node = ed.engine_id().expect("the engine button is a control");
    assert!(ed.accessibility_action(node, AccessAction::Increment) && ENGINES[ed.ui.engine] == "Standard" && ed.values.get(idx::TYPE) == 0.0);
    assert!(ed.accessibility_set_value(node, 2.0) && ENGINES[ed.ui.engine] == "Circuit");
    assert_eq!(ed.accessibility_range(node).map(|r| (r.max, r.value)), Some((3.0, 2.0)));
}

#[test]
fn the_meter_menu_opens_over_the_channel_knobs_and_goes_away() {
    let (mut ed, seen) = recording();
    let shown = |ed: &OpenPreampEditor, param: usize| ed.controls.for_param(param).is_some();
    assert!(shown(&ed, idx::INPUT) && !shown(&ed, idx::METER_AES) && !shown(&ed, idx::METER_WEIGHTING));

    meter_key(&mut ed);
    ed.damage();
    assert!(ed.ui.menu && !shown(&ed, idx::INPUT) && !shown(&ed, idx::OUTPUT_R) && shown(&ed, idx::METER_AES) && shown(&ed, idx::HIGH_PASS));
    // A drag where the input knob is does nothing while the menu covers it.
    drag(&mut ed, KNOBS[0], 40.0);
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    let (x, y) = key_of(idx::METER_TYPE, 2);
    click(&mut ed, x, y);
    let (x, y) = key_of(idx::METER_WEIGHTING, 1);
    click(&mut ed, x, y);
    let (x, y) = middle(TOGGLES[3].1);
    click(&mut ed, x, y);
    let i = [idx::METER_TYPE as u32, idx::METER_WEIGHTING as u32, idx::METER_AES as u32];
    assert_eq!(seen.borrow().iter().filter(|g| matches!(g, Gesture::Perform(..))).copied().collect::<Vec<_>>(), [Gesture::Perform(i[0], 2.0), Gesture::Perform(i[1], 1.0), Gesture::Perform(i[2], 1.0)]);
    assert!(ed.ui.menu && ed.ui.mode == meter::RMS && ed.ui.aes, "choosing keeps the menu open");

    // DONE, Escape, the key that opened it, and a click elsewhere each close it.
    let (x, y) = middle(DONE);
    click(&mut ed, x, y);
    assert!(!ed.menu && shown(&ed, idx::INPUT));
    meter_key(&mut ed);
    assert!(ed.menu && ed.key_down(Key::Escape, Modifiers::NONE) && !ed.menu);
    assert!(ed.key_down(Key::Return, Modifiers::NONE) && ed.menu, "Return on the focused meter key opens the menu");
    meter_key(&mut ed);
    assert!(!ed.menu);
    meter_key(&mut ed);
    seen.borrow_mut().clear();
    let (x, y) = middle(TOGGLES[4].1);
    click(&mut ed, x, y);
    assert!(!ed.menu && seen.borrow().contains(&Gesture::Perform(idx::CUTS as u32, 0.0)), "a click elsewhere closes the menu and still counts");
    // The source keys in the meter panels leave it open.
    meter_key(&mut ed);
    let (x, y) = key_of(idx::METER_SOURCE, 0);
    click(&mut ed, x, y);
    assert!(ed.menu);
}

#[test]
fn gain_compensation_moves_the_partner_the_other_way() {
    let (mut ed, seen) = recording();
    ed.param_changed(idx::OUTPUT, 3.0);
    drag(&mut ed, KNOBS[0], 40.0);
    assert!(seen.borrow().iter().all(|g| matches!(g, Gesture::Begin(2) | Gesture::Perform(2, _) | Gesture::End(2))), "compensation off: {:?}", seen.borrow());
    let raised = ed.values.get(idx::INPUT);
    assert!(raised > 1.0, "the drag raised the input: {raised}");

    seen.borrow_mut().clear();
    ed.param_changed(idx::GAIN_COMPENSATION, 1.0);
    drag(&mut ed, KNOBS[0], 30.0);
    let (input, output) = (ed.values.get(idx::INPUT), ed.values.get(idx::OUTPUT));
    assert!(input > raised + 1.0, "{input}");
    assert!((input + output - (raised + 3.0)).abs() < 1e-3, "the sum holds: {input} + {output}");
    let g = seen.borrow().clone();
    let (i, o) = (idx::INPUT as u32, idx::OUTPUT as u32);
    assert_eq!(g[..2], [Gesture::Begin(i), Gesture::Begin(o)], "{g:?}");
    assert_eq!(g[g.len() - 2..], [Gesture::End(o), Gesture::End(i)], "{g:?}");
    assert!(g.contains(&Gesture::Perform(o, output)) && g.contains(&Gesture::Perform(i, input)), "{g:?}");
    // The knob on screen follows its partner.
    assert_eq!(ed.controls.for_param(idx::OUTPUT).map(|c| c.value()), Some(output));

    // At the end of the partner's range the moved gain gives back what did not fit.
    ed.param_changed(idx::OUTPUT, PARAMS[idx::OUTPUT].min);
    let before = ed.values.get(idx::INPUT);
    drag(&mut ed, KNOBS[0], 30.0);
    assert_eq!(ed.values.get(idx::INPUT), before);
    assert_eq!(ed.values.get(idx::OUTPUT), PARAMS[idx::OUTPUT].min);
}

#[test]
fn controls_that_do_not_apply_ignore_the_mouse() {
    let (mut ed, seen) = recording();
    ed.param_changed(idx::LINK, 1.0);
    ed.damage();
    assert!(!ed.ui.enabled(idx::INPUT_R) && !ed.ui.enabled(idx::OUTPUT_R) && ed.ui.enabled(idx::INPUT));
    drag(&mut ed, KNOBS[2], 40.0);
    meter_key(&mut ed);
    ed.damage();
    let (x, y) = key_of(idx::METER_MODE, 1);
    click(&mut ed, x, y);
    assert!(seen.borrow().is_empty(), "linked right gain, Peak/RMS off Legacy: {:?}", seen.borrow());

    // 1.3.0's rules for the meter keys, M/S and mono.
    ed.param_changed(idx::METER_TYPE, 0.0);
    ed.param_changed(idx::MS, 1.0);
    ed.damage();
    assert!(ed.ui.enabled(idx::METER_MODE) && !ed.ui.enabled(idx::LINK) && ed.ui.enabled(idx::INPUT_R), "{:?}", ed.ui);
    for (meter_type, weighting, plus3) in [(1.0, false, false), (2.0, true, true), (4.0, true, false), (6.0, false, false)] {
        ed.param_changed(idx::METER_TYPE, meter_type);
        ed.damage();
        assert_eq!((ed.ui.enabled(idx::METER_WEIGHTING), ed.ui.enabled(idx::METER_AES)), (weighting, plus3), "meter type {meter_type}");
    }
    let shared = Arc::new(Shared::default());
    shared.set_engine(4, 44100.0, 1);
    ed.bind(Some(shared as EditorState));
    ed.param_changed(idx::OVERSAMPLING, 0.0);
    ed.damage();
    assert!(!ed.ui.stereo && !ed.ui.ms && !ed.ui.enabled(idx::MS) && !ed.ui.enabled(idx::MONO) && !ed.ui.enabled(idx::INPUT_R));
    // Oversampling at Legacy lights the factor in use; the rate shown is the preamp's.
    assert_eq!((ed.ui.selected[7], ed.ui.rate), (2, 1764));
}

#[test]
fn the_window_follows_what_1_3_0_showed() {
    let ui = |sets: &[(usize, f32)]| {
        let (mut ed, _) = editor();
        for &(param, value) in sets {
            ed.param_changed(param, value);
        }
        ed.damage();
        ed.ui
    };
    let names: Vec<&str> = [vec![], vec![(idx::CIRCUIT, 0.0)], vec![(idx::ENGINE, 1.0)], vec![(idx::BYPASS, 1.0)], vec![(idx::TYPE, 3.0)]].iter().map(|sets| ui(sets).engine_name()).collect();
    assert_eq!(names, ["HQ", "Standard", "Circuit", "Off", "Off"]);
    assert!(!ui(&[]).adaa() && ui(&[(idx::CIRCUIT, 0.0)]).adaa() && ui(&[(idx::ENGINE, 1.0)]).adaa());
    let off = ui(&[(idx::CUTS, 0.0)]);
    assert!(!off.lively(idx::HIGH_PASS) && off.enabled(idx::HIGH_PASS), "the cut knobs dim but still turn");
    assert!(ui(&[(idx::CIRCUIT, 0.0)]).lively(idx::ENGINE) && !ui(&[(idx::BYPASS, 1.0)]).lively(idx::ENGINE) && !ui(&[(idx::BYPASS, 1.0)]).lively(idx::INPUT));

    assert_eq!(paint::value_text(idx::INPUT, 0.0), "0.0 dB");
    assert_eq!(paint::value_text(idx::INPUT, -0.04), "0.0 dB");
    assert_eq!(paint::value_text(idx::INPUT, 6.0), "+6.0 dB");
    assert_eq!(paint::value_text(idx::OUTPUT, -3.5), "-3.5 dB");
    assert_eq!(paint::value_text(idx::HIGH_PASS, 220.4), "220 Hz");
    assert_eq!(paint::value_text(idx::LOW_PASS, 2200.0), "2.2 kHz");
}

#[test]
fn meter_scales_are_1_3_0s() {
    assert_eq!([meter::VU, meter::K12, 4, meter::K20, meter::DIN].map(reference), [-18.0, -12.0, -14.0, -20.0, -18.0]);
    assert!((scale_position(meter::VU, 0.0) - 0.7079).abs() < 1e-4);
    assert_eq!(scale_position(meter::K20, 0.0), 40.0 / 60.0);
    assert_eq!(scale_position(meter::DIN, -99.0), 0.0);
    let numbers = |mode| paint::marks(mode).iter().map(|m| m.1).collect::<Vec<_>>();
    assert_eq!(numbers(meter::VU), [20, 10, 7, 5, 3, 2, 1, 0, 1, 2, 3]);
    assert_eq!(numbers(4), [-40, -30, -20, -10, 0, 10]);
    assert_eq!(numbers(meter::DIN), [-50, -40, -30, -20, -10, 0]);
    assert_eq!(numbers(meter::NORDIC), [-30, -24, -18, -12, -6, 0, 6, 12]);
    assert_eq!(numbers(meter::BBC), [1, 2, 3, 4, 5, 6, 7]);
    for mode in 0..10 {
        let at: Vec<f32> = paint::marks(mode).iter().map(|m| scale_position(mode, m.0)).collect();
        assert!(at.windows(2).all(|p| p[0] < p[1]) && at[0] >= 0.0 && at[at.len() - 1] <= 1.0, "mode {mode}: {at:?}");
    }
}

#[test]
fn peak_bars_fall_hold_and_latch() {
    let mut m = MeterView::default();
    m.step([0.5, 1.0], -18.0, OUTPUT, meter::PEAK, 1.0 / 30.0);
    assert!(m.clip && m.hold == 0.0 && (m.ladder[0] + 6.02).abs() < 0.01 && m.level == -18.0);
    for _ in 0..30 {
        m.step([0.0; 2], SILENT_DB, OUTPUT, meter::PEAK, 1.0 / 30.0);
    }
    // One second on: the bars fell 24 dB, the hold has not moved, the clip lamp stays lit.
    assert!((m.ladder[1] + 24.0).abs() < 0.01 && (m.ladder[0] + 30.02).abs() < 0.01 && m.hold == 0.0 && m.clip, "{m:?}");
    for _ in 0..30 {
        m.step([0.0; 2], SILENT_DB, OUTPUT, meter::PEAK, 1.0 / 30.0);
    }
    assert!((m.hold + 6.0).abs() < 0.5, "held 1.5 s, then 12 dB a second: {}", m.hold);
    assert_eq!((MeterView::default().readout(), m.readout()), (None, None));
    m.step([0.0; 2], -0.4, OUTPUT, meter::PEAK, 0.0);
    assert_eq!(m.readout(), Some(0), "whole decibels, and no minus zero");

    let shared = Shared::default();
    shared.note(INPUT, [0.25, f32::NAN], [-12.0, -40.0]);
    shared.note(INPUT, [0.125, 0.5], [-13.0, -41.0]);
    shared.note(7, [9.0; 2], [0.0; 2]);
    assert_eq!((shared.take_peak(INPUT, 0), shared.take_peak(INPUT, 1), shared.take_peak(INPUT, 0)), (0.25, 0.5, 0.0));
    assert_eq!((shared.level(INPUT, 0), shared.level(OUTPUT, 1)), (-13.0, SILENT_DB));
}

#[test]
fn vu_and_ppm_numbers_update_slower_than_the_needle() {
    for mode in [meter::VU, meter::DIN, meter::NORDIC, meter::BBC, meter::BBC + 1] {
        let mut m = MeterView::default();
        m.step([0.0; 2], -18.4, OUTPUT, mode, 0.0);
        assert_eq!(m.readout(), Some(-18));
        m.step([0.0; 2], -6.0, OUTPUT, mode, 0.32);
        assert_eq!((m.level, m.readout()), (-6.0, Some(-18)));
        m.step([0.0; 2], -9.0, OUTPUT, mode, 0.02);
        assert_eq!(m.readout(), Some(-9));
        m.step([0.0; 2], -0.4, OUTPUT, mode, 0.34);
        assert_eq!(m.readout(), Some(0));
        m.step([0.0; 2], f32::NAN, OUTPUT, mode, 0.34);
        assert_eq!(m.readout(), None);
        m.step([0.0; 2], -6.0, OUTPUT, meter::RMS, 0.0);
        assert_eq!(m.readout(), Some(-6));
        m.step([0.0; 2], -12.0, OUTPUT, meter::RMS, 0.0);
        assert_eq!(m.readout(), Some(-12));
    }
}

/// What a person does to the window, one step at a time.
type Step = Box<dyn Fn(&mut OpenPreampEditor, &Shared)>;

fn session() -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    let mut add = |f: Step| steps.push(f);
    for i in 0..12 {
        add(Box::new(move |ed, shared| {
            let level = -40.0 + 4.0 * i as f32;
            shared.note(INPUT, [0.02 * i as f32, 0.05], [level, -30.0]);
            shared.note(OUTPUT, [0.09 * i as f32, 0.4 - 0.03 * i as f32], [level + 3.0, -20.0 - i as f32]);
            ed.tick(1.0 / 30.0);
        }));
    }
    add(Box::new(|ed, _| {
        let k = ed.k();
        ed.mouse_down(KNOBS[0].1 * k, KNOBS[0].2 * k, 1);
    }));
    for i in 1..5 {
        add(Box::new(move |ed, _| {
            let k = ed.k();
            ed.mouse_move(KNOBS[0].1 * k, (KNOBS[0].2 - 9.0 * i as f32) * k);
        }));
    }
    add(Box::new(|ed, _| ed.mouse_up(0.0, 0.0)));
    add(Box::new(|ed, _| click(ed, TOGGLES[2].1[0] + 20.0, TOGGLES[2].1[1] + 10.0)));
    add(Box::new(|ed, _| drag(ed, KNOBS[1], -35.0)));
    add(Box::new(|ed, _| drag(ed, KNOBS[5], 25.0)));
    add(Box::new(|ed, _| click(ed, TOGGLES[4].1[0] + 20.0, TOGGLES[4].1[1] + 10.0)));
    add(Box::new(|ed, _| {
        ed.key_down(Key::Tab, Modifiers::NONE);
        ed.key_up(Key::Tab, Modifiers::NONE);
    }));
    add(Box::new(|ed, _| {
        ed.key_down(Key::Up, Modifiers::NONE);
        ed.key_up(Key::Up, Modifiers::NONE);
    }));
    add(Box::new(|ed, _| {
        let k = ed.k();
        ed.wheel(KNOBS[4].1 * k, KNOBS[4].2 * k, 2.0);
    }));
    add(Box::new(|ed, shared| {
        shared.note(OUTPUT, [1.0, 1.2], [1.0, 2.0]);
        ed.tick(1.0 / 30.0);
    }));
    add(Box::new(|ed, _| click(ed, METER_PANELS[0][0] + CLIP_LAMP.0, METER_PANELS[0][1] + CLIP_LAMP.1)));
    add(Box::new(|ed, _| meter_key(ed)));
    for key in [0, 3, 7, 9] {
        add(Box::new(move |ed, _| {
            let (x, y) = key_of(idx::METER_TYPE, key);
            click(ed, x, y);
        }));
    }
    add(Box::new(|ed, _| {
        let (x, y) = middle(TOGGLES[3].1);
        click(ed, x, y);
    }));
    add(Box::new(|ed, shared| {
        shared.note(OUTPUT, [0.4, 0.2], [-9.0, -14.0]);
        ed.tick(1.0 / 30.0);
    }));
    add(Box::new(|ed, _| {
        ed.key_down(Key::Escape, Modifiers::NONE);
    }));
    for rect in [BANKS[6].rect, BANKS[5].rect, ENGINE_BUTTON, ENGINE_BUTTON, BANKS[6].rect] {
        add(Box::new(move |ed, _| {
            let (x, y) = middle(rect);
            click(ed, x, y);
        }));
    }
    add(Box::new(|ed, _| ed.param_changed(idx::OUTPUT_R, -7.5)));
    add(Box::new(|ed, _| ed.focus_changed(false)));
    for _ in 0..6 {
        add(Box::new(|ed, _| ed.tick(0.4)));
    }
    add(Box::new(|ed, _| ed.param_changed(idx::TYPE, 0.0)));
    add(Box::new(|ed, _| drag(ed, KNOBS[6], 20.0)));
    steps
}

/// The contract of partial repaints: a frame painted only where the editor reported damage is,
/// pixel for pixel, the frame a fresh window paints in full.
#[test]
fn a_damaged_frame_equals_a_full_frame() {
    for (size, scale, every) in [((W as u32, H as u32), 1.0, 3), (MIN_SIZE, 2.0, 9)] {
        let steps = session();
        let (mut ed, shared) = editor();
        ed.resize(size.0, size.1);
        ed.render(scale);
        for (n, step) in steps.iter().enumerate() {
            step(&mut ed, &shared);
            let partial = ed.damage().is_some();
            let frame = ed.render(scale).pixels.to_vec();
            if n % every != 0 && n + 1 != steps.len() {
                continue;
            }
            let (mut fresh, shared) = editor();
            fresh.resize(size.0, size.1);
            fresh.damage();
            for step in &steps[..=n] {
                step(&mut fresh, &shared);
                fresh.damage();
            }
            let full = fresh.render(scale);
            let wrong: Vec<(usize, usize)> = frame.iter().zip(full.pixels).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i % full.width, i / full.width)).collect();
            let (x, y) = (wrong.iter().map(|p| p.0), wrong.iter().map(|p| p.1));
            let bounds = (x.clone().min(), y.clone().min(), x.max(), y.max());
            assert!(wrong.is_empty(), "step {n} at {size:?} x{scale} (partial repaint: {partial}): {} pixels differ, within {bounds:?}", wrong.len());
        }
    }
}

#[test]
fn every_ui_change_matches_a_full_frame() {
    let mut steps: Vec<Step> = Vec::new();
    for open in [false, true] {
        if open {
            steps.push(Box::new(|ed, _| meter_key(ed)));
        }
        for meter_type in 0..11 {
            steps.push(Box::new(move |ed, _| ed.param_changed(idx::METER_TYPE, meter_type as f32)));
        }
    }
    for weight in 0..6 {
        steps.push(Box::new(move |ed, _| ed.param_changed(idx::METER_WEIGHTING, weight as f32)));
    }
    steps.push(Box::new(|ed, _| ed.param_changed(idx::METER_TYPE, 0.0)));
    for mode in 0..2 {
        steps.push(Box::new(move |ed, _| ed.param_changed(idx::METER_MODE, mode as f32)));
    }
    steps.push(Box::new(|ed, _| ed.param_changed(idx::METER_AES, 1.0)));
    steps.push(Box::new(|ed, _| meter_key(ed)));
    for param in [idx::MS, idx::BYPASS, idx::CUTS, idx::MONO, idx::GAIN_COMPENSATION, idx::LINK, idx::METER_SOURCE] {
        for value in [1.0, 0.0] {
            steps.push(Box::new(move |ed, _| ed.param_changed(param, value)));
        }
    }
    for _ in 0..4 {
        steps.push(Box::new(|ed, _| {
            let (x, y) = middle(ENGINE_BUTTON);
            click(ed, x, y);
        }));
    }
    for value in 0..3 {
        steps.push(Box::new(move |ed, _| ed.param_changed(idx::PAD, value as f32)));
    }
    for value in 1..4 {
        steps.push(Box::new(move |ed, _| ed.param_changed(idx::OVERSAMPLING, value as f32)));
    }
    for (factor, rate, channels) in [(2, 44100.0, 2), (4, 96000.0, 1), (1, 48000.0, 2)] {
        steps.push(Box::new(move |_, shared| shared.set_engine(factor, rate, channels)));
    }

    let (mut partial, partial_shared) = editor();
    let (mut full, full_shared) = editor();
    partial.render(1.0);
    full.render(1.0);
    for (n, step) in steps.iter().enumerate() {
        step(&mut partial, &partial_shared);
        step(&mut full, &full_shared);
        full.damage.add_all();
        let actual = partial.render(1.0);
        let expected = full.render(1.0);
        let wrong: Vec<(usize, usize)> = actual.pixels.iter().zip(expected.pixels).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| (i % expected.width, i / expected.width)).collect();
        let (x, y) = (wrong.iter().map(|p| p.0), wrong.iter().map(|p| p.1));
        let bounds = (x.clone().min(), y.clone().min(), x.max(), y.max());
        assert!(wrong.is_empty(), "step {n}: {} pixels differ within {bounds:?}", wrong.len());
    }
}

#[test]
fn a_still_window_paints_nothing() {
    let (mut ed, shared) = editor();
    shared.note(OUTPUT, [0.3, 0.3], [-20.0, -20.0]);
    ed.tick(1.0 / 30.0);
    ed.render(1.0);
    // The same level again: the bars are where they were, so nothing is damaged.
    shared.note(OUTPUT, [0.3, 0.3], [-20.0, -20.0]);
    ed.tick(0.0);
    assert_eq!(ed.damage(), Some(Vec::new()), "nothing moved");
}

/// A scale change repaints the whole frame, so the controls must not be cut to the damage before it.
#[test]
fn a_scale_change_after_small_damage_paints_every_control() {
    let (mut ed, shared) = editor();
    ed.render(1.0);
    shared.note(OUTPUT, [0.3, 0.3], [-20.0, -20.0]);
    ed.tick(1.0 / 30.0);
    assert!(ed.damage().is_some_and(|d| !d.is_empty()), "the meter moved");
    let got = ed.render(2.0).pixels.to_vec();

    let (mut fresh, shared) = editor();
    shared.note(OUTPUT, [0.3, 0.3], [-20.0, -20.0]);
    fresh.tick(1.0 / 30.0);
    let want = fresh.render(2.0).pixels.to_vec();
    let wrong = got.iter().zip(&want).filter(|(a, b)| a != b).count();
    assert_eq!(wrong, 0, "{wrong} pixels differ from a full repaint");
}

/// Every word in the window, in both layers: where it is and how big.
fn words(ed: &mut OpenPreampEditor) -> Vec<(String, Rect, f32)> {
    let mut out = Vec::new();
    let (k, menu) = (ed.k(), ed.menu);
    for (layer, scene) in ed.scenes().iter().enumerate() {
        for cmd in &scene.cmds {
            if let Cmd::Text { at, text, size, center, .. } = cmd {
                // The open meter menu covers what the plates print on the channel panels.
                let covered = menu && layer == 0 && at.y > MENU[1] * k && at.y < (MENU[1] + MENU[3]) * k;
                let w = openplugin::dri::text::width(text, *size);
                let x = if *center { at.x - w * 0.5 } else { at.x };
                if !covered {
                    out.push((text.clone(), Rect::new(x, at.y - size * 0.5, w, *size), *size));
                }
            }
        }
    }
    out
}

/// No text under 8 points, none outside the window, and no two labels on top of each other, at
/// the smallest and the opening size, for every meter type (the dials print different numbers).
#[test]
fn text_is_whole_apart_and_readable() {
    for size in [MIN_SIZE, (W as u32, H as u32)] {
        for meter_type in 0..PARAMS[idx::METER_TYPE].choices.len() {
            let (mut ed, _) = editor();
            ed.resize(size.0, size.1);
            // Every other meter type with the meter menu open.
            if meter_type % 2 == 1 {
                meter_key(&mut ed);
            }
            for (param, value) in [(idx::METER_TYPE, meter_type as f32), (idx::MS, 1.0), (idx::GAIN_COMPENSATION, 1.0), (idx::METER_WEIGHTING, 5.0), (idx::METER_AES, 1.0), (idx::LOW_PASS, 20000.0)] {
                ed.param_changed(param, value);
            }
            let words: Vec<_> = words(&mut ed).into_iter().filter(|w| !w.0.trim().is_empty()).collect();
            assert!(words.len() > 100, "{} words", words.len());
            for (text, r, points) in &words {
                assert!(*points >= 7.99, "{text:?} is {points} points at {size:?}");
                assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= size.0 as f32 && r.bottom() <= size.1 as f32, "{text:?} leaves the window at {size:?}: {r:?}");
            }
            for (i, (a, ra, _)) in words.iter().enumerate() {
                for (b, rb, _) in &words[i + 1..] {
                    // A legend is printed as a few copies of itself a fraction of a point apart.
                    let same = a == b && (ra.x - rb.x).abs() < 4.0 && (ra.y - rb.y).abs() < 4.0;
                    let (ra, rb) = (ra.reduced(0.5, 1.5), rb.reduced(0.5, 1.5));
                    let apart = ra.right() <= rb.x || rb.right() <= ra.x || ra.bottom() <= rb.y || rb.bottom() <= ra.y;
                    assert!(same || apart, "{a:?} and {b:?} overlap at {size:?}, meter type {meter_type}: {ra:?} {rb:?}");
                }
            }
        }
    }
}

/// `cargo test --release --lib frame_cost -- --ignored --nocapture`: milliseconds a frame at 2x
/// and the share of the window repainted, for each thing that makes the window redraw.
#[test]
#[ignore = "a benchmark: run it alone, in release"]
fn frame_cost() {
    let scale = 2.0;
    let area = |d: &Option<Vec<DamageRect>>| match d {
        None => 100.0,
        Some(rects) => rects.iter().map(|r| r.w * r.h).sum::<f32>() / (W * H) * 100.0,
    };
    let run = |name: &str, ed: &mut OpenPreampEditor, shared: &Shared, each: &dyn Fn(&mut OpenPreampEditor, &Shared, usize)| {
        const FRAMES: usize = 30;
        let (mut ms, mut worst, mut dirty) = (0.0, 0.0f64, 0.0);
        for n in 0..FRAMES {
            each(ed, shared, n);
            let damage = ed.damage();
            dirty += area(&damage);
            let start = std::time::Instant::now();
            ed.render(scale);
            let took = start.elapsed().as_secs_f64() * 1e3;
            ms += took;
            worst = worst.max(took);
        }
        println!("{name:<34} {:>7.2} ms/frame  worst {worst:>7.2}  {:>5.1} % of the window", ms / FRAMES as f64, dirty / FRAMES as f32);
    };
    for (model, name) in PARAMS[idx::TYPE].choices.iter().enumerate() {
        let (mut ed, shared) = editor();
        ed.param_changed(idx::TYPE, model as f32);
        let start = std::time::Instant::now();
        ed.render(scale);
        println!("{name}: first frame (plates and all) {:.0} ms", start.elapsed().as_secs_f64() * 1e3);
        run("  idle", &mut ed, &shared, &|ed, _, _| ed.tick(1.0 / 30.0));
        run("  meters moving", &mut ed, &shared, &|ed, shared, n| {
            let x = (n as f32 * 0.7).sin() * 0.5 + 0.5;
            shared.note(INPUT, [0.1 + 0.5 * x, 0.6 - 0.5 * x], [-30.0 + 20.0 * x, -12.0 - 20.0 * x]);
            shared.note(OUTPUT, [0.2 + 0.7 * x, 0.9 - 0.7 * x], [-26.0 + 20.0 * x, -8.0 - 20.0 * x]);
            ed.tick(1.0 / 30.0);
        });
        run("  output knob dragged", &mut ed, &shared, &|ed, _, n| {
            if n == 0 {
                ed.mouse_down(KNOBS[1].1, KNOBS[1].2, 1);
            }
            ed.mouse_move(KNOBS[1].1, KNOBS[1].2 - 3.0 * n as f32);
        });
        ed.mouse_up(0.0, 0.0);
        run("  the same drag again (cached)", &mut ed, &shared, &|ed, _, n| {
            if n == 0 {
                ed.param_changed(idx::OUTPUT, 0.0);
                ed.mouse_down(KNOBS[1].1, KNOBS[1].2, 1);
            }
            ed.mouse_move(KNOBS[1].1, KNOBS[1].2 - 3.0 * n as f32);
        });
        ed.mouse_up(0.0, 0.0);
        run("  input knob dragged, meters moving", &mut ed, &shared, &|ed, shared, n| {
            if n == 0 {
                ed.mouse_down(KNOBS[0].1, KNOBS[0].2, 1);
            }
            ed.mouse_move(KNOBS[0].1, KNOBS[0].2 - 3.0 * n as f32);
            shared.note(OUTPUT, [0.3 + 0.02 * n as f32, 0.5], [-20.0 + n as f32 * 0.5, -18.0]);
            ed.tick(1.0 / 30.0);
        });
        ed.mouse_up(0.0, 0.0);
        run("  meter type changed every frame", &mut ed, &shared, &|ed, _, n| ed.param_changed(idx::METER_TYPE, (n % 11) as f32));
    }
}

/// `OPENPREAMP_SHOTS=<folder> [SHOT_SCALE=2] cargo test --release --lib snapshots -- --ignored`
#[test]
#[ignore = "writes pictures for a person to look at"]
fn snapshots() {
    let dir = std::path::PathBuf::from(std::env::var("OPENPREAMP_SHOTS").expect("OPENPREAMP_SHOTS names a folder"));
    let scale = std::env::var("SHOT_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let save = |name: &str, frame: &Frame| {
        let mut out = format!("P6\n{} {}\n255\n", frame.width, frame.height).into_bytes();
        out.extend(frame.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        std::fs::File::create(dir.join(format!("{name}.ppm"))).and_then(|mut f| f.write_all(&out)).expect("write the picture");
    };
    let feed = |ed: &mut OpenPreampEditor, shared: &Shared| {
        shared.set_engine(2, 48000.0, 2);
        shared.note(INPUT, [0.25, 0.2], [-14.0, -16.0]);
        shared.note(OUTPUT, [0.5, 0.45], [-17.0, -19.5]);
        ed.tick(1.0 / 30.0);
    };
    for (model, name) in PARAMS[idx::TYPE].choices.iter().enumerate() {
        let (mut ed, shared) = editor();
        ed.param_changed(idx::TYPE, model as f32);
        feed(&mut ed, &shared);
        save(name, &ed.render(scale));
    }
    // Every meter type, with the settings that change the rest of the window turned over.
    for (i, name) in PARAMS[idx::METER_TYPE].choices.iter().enumerate() {
        let (mut ed, shared) = editor();
        let on = |yes: bool| f32::from(u8::from(yes));
        for (param, value) in [(idx::METER_TYPE, i as f32), (idx::MS, on(i % 2 == 1)), (idx::GAIN_COMPENSATION, 1.0), (idx::METER_WEIGHTING, (i % 6) as f32), (idx::METER_AES, 1.0)] {
            ed.param_changed(param, value);
        }
        for (param, value) in [(idx::LINK, on(i % 3 == 0)), (idx::BYPASS, on(i == 5)), (idx::CIRCUIT, on(i != 7)), (idx::METER_SOURCE, on(i % 4 != 1)), (idx::INPUT, i as f32 * 2.0 - 6.0)] {
            ed.param_changed(param, value);
        }
        feed(&mut ed, &shared);
        shared.note(OUTPUT, [1.0, 0.1], [-17.0 + i as f32, -30.0]);
        ed.tick(1.0 / 30.0);
        ed.key_down(Key::Tab, Modifiers::NONE);
        save(&format!("meter-{name}"), &ed.render(scale));
    }
    for (model, name) in [(1.0, "menu-N-Type"), (0.0, "menu-Brit")] {
        let (mut ed, shared) = editor();
        ed.param_changed(idx::TYPE, model);
        ed.param_changed(idx::METER_TYPE, 2.0);
        ed.param_changed(idx::METER_WEIGHTING, 1.0);
        feed(&mut ed, &shared);
        meter_key(&mut ed);
        save(name, &ed.render(scale));
    }
    let (mut ed, shared) = editor();
    ed.resize(MIN_SIZE.0, MIN_SIZE.1);
    feed(&mut ed, &shared);
    save("smallest", &ed.render(scale));
}

/// A knob is repainted inside its cell only, so the cell has to hold the whole picture of the lit
/// knob in every look and at every angle: its shadow reaches well past the radius.
#[test]
fn knob_cells_hold_the_lit_knobs() {
    for model in 0..PARAMS[idx::TYPE].choices.len() * 2 {
        // Each look at the opening size and at the smallest, where the picture's margin is largest.
        let (mut ed, _) = editor();
        if model % 2 == 1 {
            ed.resize(MIN_SIZE.0, MIN_SIZE.1);
        }
        let k = ed.k();
        ed.param_changed(idx::TYPE, (model / 2) as f32);
        for step in 0..=8 {
            for knob in KNOBS {
                ed.param_changed(knob.0, PARAMS[knob.0].from_normalized(step as f32 / 8.0));
            }
            ed.render(1.0);
            let pictures: Vec<Rect> = ed.canvas.last_scene().cmds.iter().filter_map(|cmd| if let Cmd::Image { dest, .. } = cmd { Some(*dest) } else { None }).collect();
            assert_eq!(pictures.len(), KNOBS.len(), "every knob is drawn lit");
            for dest in pictures {
                let centre = dest.center();
                let knob = KNOBS.iter().find(|n| (n.1 * k - centre.x).abs() < n.3 * k && (n.2 * k - centre.y).abs() < n.3 * k).expect("a picture is a knob");
                let cell = paint::knob_cell(k, knob);
                assert!(dest.x >= cell.x && dest.y >= cell.y && dest.right() <= cell.right() && dest.bottom() <= cell.bottom(), "look {model}, step {step}: {dest:?} outside {cell:?}");
            }
        }
    }
}
