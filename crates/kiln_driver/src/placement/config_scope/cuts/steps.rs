//! Count the work specific to the range query above its placement verdict.
//! In particular, returning a run of rows must not revisit its members.
use std::fmt::Write;
use std::sync::Arc;

use super::{PlacementHazardVariant, PlacementOptions};
use crate::front_end::{FrontEndOptions, run_front_end};
use kiln_pp::PpRecordScope;
use kiln_source::Overlay;

pub(in super::super) enum Step {
    Expand,
    Replay,
    Visit,
    Reuse,
}

thread_local! {
    static COUNTS: std::cell::Cell<[usize; 4]> = const { std::cell::Cell::new([0; 4]) };
}

pub(in super::super) fn count(step: Step) {
    let mut c = COUNTS.get();
    c[step as usize] += 1;
    COUNTS.set(c);
}

fn measure(headers: usize) {
    let dir = std::env::temp_dir().join(format!("hazard-scaling-{}-{headers}", std::process::id()));
    let mut overlay = Overlay::new();
    let mut src = String::new();
    for i in 0..headers {
        let name = format!("item{i}.h");
        let header = format!("#ifdef CONDITION{i}\nnamespace unseen{i} {{\n#endif\n");
        overlay.create(&dir.join(&name), Arc::from(header.as_bytes())).unwrap();
        writeln!(src, "#include \"{name}\"").unwrap();
    }
    let mut offsets = Vec::new();
    for i in 0..1000 {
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
        let file = fe.main_file.unwrap();
        let options = PlacementOptions::off().with_observed_unit_scope();
        let query = |at| fe.placement_hazard_cut(file, at, &options);
        COUNTS.set([0; 4]);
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
                d.rows.iter().map(|r| r.0.len()).sum::<usize>(),
            )
        };
        assert_eq!(size(), (headers, headers, headers, headers));
        let initial = COUNTS.replace([0; 4]);
        assert_eq!(initial, [headers, headers, headers, 0]);
        for &at in &offsets {
            let cut = query(at);
            assert!(cut.verdict.is_ok());
            assert_eq!(cut.table(), first.table());
            assert_eq!(cut.ranges, first.ranges);
        }
        let warm = COUNTS.get();
        eprintln!("{headers} headers, cold {initial:?}, 1000 queries {warm:?}");
        assert_eq!(warm, [0, 0, 0, offsets.len()]);
        assert_eq!(size(), (headers, headers, headers, headers));
    })
    .unwrap();
    assert_eq!((report.driver_errors, report.errors), (0, 0), "{:?}", report.first_error);
    report.value.unwrap();
}

#[test]
fn expand_each_instance_once_and_return_one_range_per_cut() {
    measure(4);
    measure(64);
}
