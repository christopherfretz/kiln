//! The numeric proof must check computed includes on every accepted fallback path.

use super::{
    AssumedObservedArms, BTreeSet, ExternalMacroNeutrality, PlacementAssumptions, PlacementOptions,
    PpRecordScope, Unit, UnknownNeutralityReason, WP5296_SCOPE, WaivedArmTarget, before,
    external_macro_neutrality_with_options, scratch, with_front_end, wp5296_fallback_arm,
    wp5296_native_namespaces,
};

const GUARD: &str = "#if !defined(UINT64_MAX)";
const CFG: &str =
    "#ifndef CFG_H\n#define CFG_H\n#ifndef X\n#define safe provider\n#endif\n#endif\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fallback {
    Entered,
    Resource,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operand {
    Fixed,
    Switched,
    Rescan,
    Argument,
    Undef,
    Live,
    Header,
}

impl Operand {
    fn directives(self) -> &'static str {
        match self {
            Self::Fixed => "#define HDR <provider.h>",
            Self::Switched => {
                "#ifdef X\n#define HDR <evil.h>\n#else\n#define HDR <provider.h>\n#endif"
            }
            Self::Rescan => "#define HDR <provider.h>\n#ifdef X\n#define provider evil\n#endif",
            Self::Argument => {
                "#define MAKE(x) <x.h>\n#define HDR MAKE(provider)\n#ifdef X\n#define provider evil\n#endif"
            }
            Self::Undef => {
                "#define evil provider\n#ifdef X\n#undef evil\n#endif\n#define HDR <evil.h>"
            }
            Self::Live => "#define HDR <safe.h>\n#ifndef X\n#define safe provider\n#endif",
            Self::Header => "#define HDR <safe.h>\n#include <cfg.h>",
        }
    }
}

fn implicit(file: &str, chain_id: u32, offset: usize) -> WaivedArmTarget {
    let at = u32::try_from(offset).unwrap();
    WaivedArmTarget::ConditionalArm {
        file: file.to_owned(),
        chain_id,
        arm_index: 1,
        byte_range: (at, at + 6),
        condition_text: "implicit #else".to_owned(),
    }
}

fn expected(u: &Unit<'_>, source: &str, kind: Fallback, op: Operand) -> AssumedObservedArms {
    let mut arms = BTreeSet::new();
    match op {
        Operand::Fixed => {}
        Operand::Live => {
            arms.insert(implicit(u.sm.file_name(u.main), 0, before(source, "#endif")));
        }
        Operand::Header => {
            let cfg = u.sm.file_name(u.file("cfg.h"));
            arms.insert(implicit(cfg, 1, before(CFG, "#endif")));
            arms.insert(implicit(cfg, 0, CFG.rfind("#endif").unwrap()));
        }
        _ => {
            arms.insert(wp5296_fallback_arm(u, source, 0, "#ifdef X"));
        }
    }
    if kind != Fallback::Resource {
        arms.insert(WaivedArmTarget::ConditionalArm {
            file: u.sm.file_name(u.file("DataTypes.h")).to_owned(),
            chain_id: 0,
            arm_index: 0,
            byte_range: (0, u32::try_from(GUARD.len()).unwrap()),
            condition_text: GUARD.to_owned(),
        });
    }
    if kind != Fallback::Entered {
        let wrapper = include_str!("../../../../resource/include/stdint.h");
        let id = u.sm.file_ids().find(|&id| u.sm.text(id) == wrapper).unwrap();
        // Full records without skipped-target resolution also owe the MVS
        // include-next site. It is distinct from the freestanding arm.
        let include = "#include_next <stdint.h>";
        arms.insert(WaivedArmTarget::SkippedInclude {
            file: u.sm.file_name(id).to_owned(),
            chain_id: 2,
            arm_index: 0,
            byte_range: super::wp5296_directive_range(wrapper, include),
            include_text: include.to_owned(),
        });
        let at = u32::try_from(before(wrapper, "#else\n\n/* C99 7.18.1.1 Exact-width")).unwrap();
        arms.insert(WaivedArmTarget::ConditionalArm {
            file: u.sm.file_name(id).to_owned(),
            chain_id: 3,
            arm_index: 1,
            byte_range: (at, at + 5),
            condition_text: "#else".to_owned(),
        });
    }
    AssumedObservedArms::Known(arms)
}

fn check(u: &Unit<'_>, source: &str, kind: Fallback, op: Operand) {
    let query =
        |options| external_macro_neutrality_with_options(u.ast, u.sm, u.pp, "UINT64_MAX", &options);
    let off = query(PlacementOptions::off());
    assert_eq!(
        off.verdict,
        ExternalMacroNeutrality::Unknown(UnknownNeutralityReason::SkippedDefine)
    );
    assert_eq!(off.assumptions, PlacementAssumptions::NONE);
    assert_eq!(off.assumed_observed_arms, AssumedObservedArms::None);
    let want = expected(u, source, kind, op);
    for options in [
        PlacementOptions::with_a6(),
        PlacementOptions::with_a5_discover_all().with_a6_observed_configurations(true),
    ] {
        let ev = query(options);
        assert_eq!(ev.verdict, ExternalMacroNeutrality::HeadNeutral, "{kind:?} {source}");
        assert_eq!(ev.assumptions, PlacementAssumptions::A6_OBSERVED_CONFIGURATIONS);
        assert_eq!(ev.assumed_observed_arms, want, "{kind:?} {source}");
    }
}

fn exercise(kind: Fallback, operands: &[Operand]) {
    let dir = scratch::scratch("wp5301-include-paths");
    let system = dir.join("system");
    std::fs::create_dir(&system).unwrap();
    let resource = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resource/include");
    let args =
        ["-nostdinc", "-isystem", resource.to_str().unwrap(), "-isystem", system.to_str().unwrap()];
    let literal = "#define UINT64_MAX 18446744073709551615UL\n";
    let provider = if kind == Fallback::Entered { literal } else { "#include <stdint.h>\n" };
    std::fs::write(system.join("provider.h"), provider).unwrap();
    std::fs::write(system.join("stdint.h"), literal).unwrap();
    std::fs::write(system.join("cfg.h"), CFG).unwrap();
    for file in ["evil.h", "safe.h"] {
        std::fs::write(system.join(file), format!("#define UINT64_MAX {WP5296_SCOPE}\n")).unwrap();
    }
    std::fs::write(
        dir.join("DataTypes.h"),
        format!("{GUARD}\n#define UINT64_MAX 0xffffffffffffffffULL\n#endif\n"),
    )
    .unwrap();
    let header = if kind == Fallback::Resource { "" } else { "#include \"DataTypes.h\"\n" };
    for &op in operands {
        for include in ["#include HDR", "#define INDIRECT HDR\n#include INDIRECT"] {
            let src = format!(
                "{}\n{include}\n{header}namespace legacy {{ unsigned long long value() {{ return UINT64_MAX; }} int stay(); }}\n",
                op.directives()
            );
            for (clang, compat) in
                [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
            {
                if op != Operand::Fixed {
                    wp5296_native_namespaces(clang, dir.as_ref(), &src, &args, &["-DX"]);
                }
                with_front_end(dir.as_ref(), compat, &args, &src, PpRecordScope::Full, |u| {
                    check(&u, &src, kind, op);
                });
            }
        }
    }
}

#[test]
fn wp5301_exact_entered_and_resource_receipts() {
    for path in [Fallback::Entered, Fallback::Resource, Fallback::Both] {
        exercise(path, &[Operand::Fixed]);
    }
}

#[test]
fn wp5301_switched_and_rescanned_operands() {
    for path in [Fallback::Entered, Fallback::Resource, Fallback::Both] {
        exercise(path, &[Operand::Switched, Operand::Rescan, Operand::Argument, Operand::Undef]);
    }
}

#[test]
fn wp5301_live_definition_paths() {
    for path in [Fallback::Entered, Fallback::Resource, Fallback::Both] {
        exercise(path, &[Operand::Live, Operand::Header]);
    }
}
