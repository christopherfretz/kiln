//! Count the work specific to the range query above its placement verdict.
//! In particular, returning a run of rows must not revisit its members.
use std::fmt::Write;
use std::sync::Arc;

use super::{CutOrder, Data, PlacementHazardVariant, PlacementOptions, Row, same_hazard_payload};
use crate::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_pp::PpRecordScope;
use kiln_source::Overlay;

pub(in super::super) enum Step {
    Expand,
    Replay,
    Visit,
    Reuse,
    Compare,
}

thread_local! {
    static COUNTS: std::cell::Cell<[usize; 5]> = const { std::cell::Cell::new([0; 5]) };
}

pub(in super::super) fn count(step: Step) {
    let mut c = COUNTS.get();
    c[step as usize] += 1;
    COUNTS.set(c);
}

fn with_headers(
    headers: usize,
    members: usize,
    precheck: bool,
    inspect: impl FnOnce(&FrontEnd<'_, '_>, &str, &[u32]) + Send,
) {
    let dir = std::env::temp_dir().join(format!("hazard-scaling-{}-{headers}", std::process::id()));
    let mut overlay = Overlay::new();
    let mut src = String::new();
    for i in 0..headers {
        let name = format!("item{i}.h");
        let header = format!("#ifdef CONDITION{i}\nnamespace unseen{i} {{\n#endif\n");
        overlay.create(&dir.join(&name), Arc::from(header.as_bytes())).unwrap();
        writeln!(src, "#include \"{name}\"").unwrap();
    }
    if precheck {
        src.push_str("#define CHECK defined(X)\n");
    }
    let mut offsets = Vec::new();
    for i in 0..members {
        offsets.push(u32::try_from(src.len()).unwrap());
        writeln!(src, "int member{i}();").unwrap();
    }
    let file = dir.join("unit.cpp");
    overlay.create(&file, Arc::from(src.as_bytes())).unwrap();
    let opts = FrontEndOptions {
        pp_record: true,
        pp_record_scope: PpRecordScope::Full,
        decl_extents: true,
        overlay: Some(Arc::new(overlay)),
        ..FrontEndOptions::default()
    };
    let args = ["-std=c++20".to_owned(), "-fsyntax-only".into(), file.to_str().unwrap().to_owned()];
    let report = run_front_end("kiln++", &args, opts, |fe| {
        inspect(fe, &src, &offsets);
    })
    .unwrap();
    assert_eq!((report.driver_errors, report.errors), (0, 0), "{:?}", report.first_error);
    report.value.unwrap();
}

fn measure(headers: usize) {
    with_headers(headers, 1000, false, |fe, src, offsets| {
        let file = fe.main_file.unwrap();
        let options = PlacementOptions::off().with_observed_unit_scope();
        let query = |at| fe.placement_hazard_cut(file, at, &options);
        COUNTS.set([0; 5]);
        let first = query(offsets[0]);
        assert!(first.verdict.is_ok());
        assert_eq!(first.ranges.len(), 1);
        assert_eq!(first.ranges[0].rows, 0..headers);
        assert_eq!(first.ranges[0].variant, PlacementHazardVariant::Before);
        let size = || {
            let d = first.table.data();
            (
                d.children.len(),
                d.raw.len(),
                d.rows.len(),
                d.rows.iter().map(|r| r.records.len()).sum::<usize>(),
            )
        };
        assert_eq!(size(), (headers, headers, headers, headers));
        let initial = COUNTS.replace([0; 5]);
        assert_eq!(initial, [headers, headers, headers, 0, 0]);
        for &at in offsets {
            let cut = query(at);
            assert!(cut.verdict.is_ok());
            assert_eq!(cut.table(), first.table());
            assert_eq!(cut.ranges, first.ranges);
        }
        let warm = COUNTS.get();
        eprintln!("{headers} headers, cold {initial:?}, 1000 queries {warm:?}");
        assert_eq!(warm, [0, 0, 0, offsets.len(), 0]);
        assert_eq!(size(), (headers, headers, headers, headers));

        // Vary the prefix so the last block cannot answer these queries.
        // All of the child event lists should still be warm.
        COUNTS.set([0; 5]);
        for _ in 0..3 {
            for (i, (end, _)) in src.match_indices('\n').take(headers).enumerate() {
                let cut = query(u32::try_from(end + 1).unwrap());
                assert!(cut.verdict.is_ok());
                assert_eq!(cut.ranges[0].rows, 0..i + 1);
            }
        }
        let prefixes = COUNTS.get();
        eprintln!("{headers} headers, changed prefixes {prefixes:?}");
        assert!(prefixes[Step::Replay as usize] > 0);
        assert_eq!(prefixes[Step::Expand as usize], 0);
        assert_eq!(size(), (headers, headers, headers, headers));
    });
}

#[test]
fn expand_each_instance_once_and_return_one_range_per_cut() {
    measure(4);
    measure(64);
}

#[test]
fn command_site_comparisons_stay_bounded() {
    use PlacementHazardVariant::{After, Before, Explicit};
    with_headers(8, 1000, true, |fe, _, offsets| {
        let file = fe.main_file.unwrap();
        let opts = PlacementOptions::off().with_observed_unit_scope();
        let mut keys = Vec::new();
        let mut peak = 0;
        for &at in offsets {
            COUNTS.set([0; 5]);
            let cut = fe.placement_hazard_cut(file, at, &opts);
            assert!(cut.verdict.is_ok());
            let site = &cut.ranges[0];
            assert!(matches!(site.variant, Explicit(_)));
            assert_eq!(site.rows, 0..1);
            assert!(cut.finding(0, Before).is_none());
            assert!(cut.finding(0, After).is_none());
            keys.push(site.variant);
            peak = peak.max(COUNTS.get()[Step::Compare as usize]);
        }
        assert_eq!(keys.iter().collect::<std::collections::BTreeSet<_>>().len(), offsets.len());
        let table = fe.placement_hazard_cut(file, offsets[0], &opts).table;
        let counts = || {
            let data = table.data();
            (data.raw.len(), data.rows.iter().map(|row| row.records.len()).sum::<usize>())
        };
        let stored = counts();
        for (&at, &key) in offsets.iter().zip(&keys).rev() {
            COUNTS.set([0; 5]);
            let cut = fe.placement_hazard_cut(file, at, &opts);
            assert_eq!(cut.ranges[0].variant, key);
            assert_eq!(
                cut.finding(0, key).unwrap().raising_site.as_ref().unwrap().byte_range.0,
                at
            );
            peak = peak.max(COUNTS.get()[Step::Compare as usize]);
        }
        assert_eq!(counts(), stored);
        eprintln!("maximum record comparisons per cut: {peak}");
        // One representative and, on a repeated site, its exact raw record.
        assert!((1..=2).contains(&peak));
    });
}

#[test]
fn source_sites_get_separate_default_records() {
    use PlacementHazardVariant::{Before, Explicit};
    with_headers(2, 1, false, |fe, _, offsets| {
        let file = fe.main_file.unwrap();
        let opts = PlacementOptions::off().with_observed_unit_scope();
        let cut = fe.placement_hazard_cut(file, offsets[0], &opts);
        assert_eq!(cut.ranges.len(), 1);
        assert_eq!(cut.ranges[0].variant, Before);
        assert_eq!(cut.ranges[0].rows, 0..2);
        assert!(cut.finding(0, Explicit(0)).is_none());
        let first = cut.finding(0, Before).unwrap();
        let second = cut.finding(1, Before).unwrap();
        assert_ne!(first.raising_site, second.raising_site);
        assert_ne!(
            first.observed.as_ref().unwrap().instance,
            second.observed.as_ref().unwrap().instance
        );

        // Deduplication hides one of two equal payloads in the same
        // instance. Exercise the table before that selection. Keep the
        // payload and the origin fixed while varying the reported site,
        // then repeat with the other entered instance.
        let original = cut.table.data();
        let raw = &original.raw[0];
        let mut twin = raw.h.clone();
        twin.raising_site.as_mut().unwrap().byte_range = (1, 1);
        assert_ne!(raw.h.raising_site, twin.raising_site);
        assert!(same_hazard_payload(&raw.h, &twin));
        for other in [raw.origin, original.raw[1].origin] {
            let mut data = Data::default();
            let original_id = data.intern(false, raw.h.clone(), raw.origin);
            let twin_id = data.intern(false, twin.clone(), other);
            let original_row = data.raw[original_id].row;
            let twin_row = data.raw[twin_id].row;
            assert_ne!(original_row, twin_row);
            let mut h = (*first).clone();
            h.raising_site.clone_from(&twin.raising_site);
            assert!(same_hazard_payload(&first, &h));
            h.observed =
                if other == raw.origin { first.observed.clone() } else { second.observed.clone() };
            assert_eq!(data.rows[original_row].intern((*first).clone()), Before);
            assert_eq!(data.rows[twin_row].intern(h), Before);
        }
    });
}

#[test]
fn the_first_after_record_keeps_its_key() {
    use PlacementHazardVariant::{After, Before, Explicit};
    with_headers(1, 1, false, |fe, _, offsets| {
        let opts = PlacementOptions::off().with_observed_unit_scope();
        let cut = fe.placement_hazard_cut(fe.main_file.unwrap(), offsets[0], &opts);
        // Exercise the row directly with two distinct after-cut records.
        let mut first = (*cut.finding(0, Before).unwrap()).clone();
        first.observed.as_mut().unwrap().order = CutOrder::After;
        let mut second = first.clone();
        second.raising_site.as_mut().unwrap().byte_range = (1, 1);
        assert_ne!(first.raising_site, second.raising_site);

        let mut row = Row::default();
        assert_eq!(row.intern(first.clone()), After);
        assert_eq!(row.intern(second.clone()), Explicit(1));
        assert_eq!(row.get(After).unwrap().as_ref(), &first);
        assert_eq!(row.get(Explicit(1)).unwrap().as_ref(), &second);
    });
}
