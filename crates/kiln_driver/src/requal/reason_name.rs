//! Stable names of [`RequalReason`] (spec/ast.md §4.3.3, "Names of the
//! refusal reasons").
//!
//! The names are a public contract and are written out here: they are never
//! derived from `Debug`. No match has a wildcard arm, so a new variant does
//! not compile until it has a name. A name in use is never changed, also not
//! when its variant is renamed.

use super::{
    LandingReason, RequalReason, SplitDirectivePairConflict, SplitDirectiveRespellingConflict,
    SplitRetainedStubRefusal, UnchangedDeclarator,
};

impl RequalReason {
    /// The stable name of this reason, for grouping and reports.
    ///
    /// A reason that carries a cause has the cause's name after a `/`:
    /// `Unchanged/CLanguageLinkage`, `DirectivePairs/RetainedStub/NoPair`.
    /// Any other payload (a declaration, a macro name, a linkage record) is
    /// not part of the name. The full list is in spec/ast.md §4.3.3.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotLeader => "NotLeader",
            Self::NoNameToken => "NoNameToken",
            Self::InsideMacroInvocation => "InsideMacroInvocation",
            Self::Landing(cause) => landing(cause),
            Self::DependentName => "DependentName",
            Self::DependentMemberQualifier => "DependentMemberQualifier",
            Self::ObjectClassLookup => "ObjectClassLookup",
            Self::InjectedClassName => "InjectedClassName",
            Self::NotNamespaceMember => "NotNamespaceMember",
            Self::HiddenEntity => "HiddenEntity",
            Self::DeclaresTag => "DeclaresTag",
            Self::FindsMovedTag => "FindsMovedTag",
            Self::DeclaratorId => "DeclaratorId",
            Self::FriendDeclares => "FriendDeclares",
            Self::FriendMemberDeclarator => "FriendMemberDeclarator",
            Self::KeptClassRedeclaration => "KeptClassRedeclaration",
            Self::MemberSpecialization => "MemberSpecialization",
            Self::ConversionTypeLookup => "ConversionTypeLookup",
            Self::DeclarativeRow => "DeclarativeRow",
            Self::QualifierUnstable => "QualifierUnstable",
            Self::SignatureUnstable => "SignatureUnstable",
            Self::GccPortability => "GccPortability",
            Self::QualifierGlues => "QualifierGlues",
            Self::QualifierIsMacro(_) => "QualifierIsMacro",
            Self::TriviaInExtent => "TriviaInExtent",
            Self::UnsupportedForm => "UnsupportedForm",
            Self::TrailingReturnForm => "TrailingReturnForm",
            Self::TrailingReturnLookup => "TrailingReturnLookup",
            Self::DirectiveSite => "DirectiveSite",
            Self::DirectiveNomination => "DirectiveNomination",
            Self::DirectivePairs(cause) => directive_pairs(cause),
            Self::DirectiveRespelling(cause) => directive_respelling(cause),
            Self::Forwarder => "Forwarder",
            Self::NoEvidence => "NoEvidence",
            Self::Unchanged(UnchangedDeclarator::CLanguageLinkage(_)) => {
                "Unchanged/CLanguageLinkage"
            }
            Self::LayoutNotRecorded => "LayoutNotRecorded",
        }
    }
}

const fn landing(cause: LandingReason) -> &'static str {
    match cause {
        LandingReason::NoRecord => "Landing/NoRecord",
        LandingReason::Restored => "Landing/Restored",
        LandingReason::Unrecorded => "Landing/Unrecorded",
        LandingReason::Stringized => "Landing/Stringized",
        LandingReason::StringizedUnknown => "Landing/StringizedUnknown",
        LandingReason::LengthObserved => "Landing/LengthObserved",
        LandingReason::Pasted => "Landing/Pasted",
        LandingReason::Dropped => "Landing/Dropped",
        LandingReason::Invoked => "Landing/Invoked",
        LandingReason::Directive => "Landing/Directive",
        LandingReason::Empty => "Landing/Empty",
        LandingReason::NoLandingRow => "Landing/NoLandingRow",
        LandingReason::LandingDiffers => "Landing/LandingDiffers",
        LandingReason::QualifierIsParameter => "Landing/QualifierIsParameter",
        LandingReason::MacroRedefined => "Landing/MacroRedefined",
        LandingReason::EarlierInExpansion => "Landing/EarlierInExpansion",
    }
}

const fn directive_pairs(cause: SplitDirectivePairConflict) -> &'static str {
    match cause {
        SplitDirectivePairConflict::Empty => "DirectivePairs/Empty",
        SplitDirectivePairConflict::DuplicateDirective(_) => "DirectivePairs/DuplicateDirective",
        SplitDirectivePairConflict::DuplicateGuardId(_) => "DirectivePairs/DuplicateGuardId",
        SplitDirectivePairConflict::DifferentOpening(_) => "DirectivePairs/DifferentOpening",
        SplitDirectivePairConflict::OverlappingNominee(_) => "DirectivePairs/OverlappingNominee",
        SplitDirectivePairConflict::RetainedStub(_, cause) => retained_stub(cause),
    }
}

const fn retained_stub(cause: SplitRetainedStubRefusal) -> &'static str {
    match cause {
        SplitRetainedStubRefusal::NoPair => "DirectivePairs/RetainedStub/NoPair",
        SplitRetainedStubRefusal::Duplicate => "DirectivePairs/RetainedStub/Duplicate",
        SplitRetainedStubRefusal::WrongPath => "DirectivePairs/RetainedStub/WrongPath",
        SplitRetainedStubRefusal::InlineNamespace(_) => {
            "DirectivePairs/RetainedStub/InlineNamespace"
        }
        SplitRetainedStubRefusal::MacroSite => "DirectivePairs/RetainedStub/MacroSite",
        SplitRetainedStubRefusal::MacroName(_) => "DirectivePairs/RetainedStub/MacroName",
        SplitRetainedStubRefusal::NotDeclarationBoundary => {
            "DirectivePairs/RetainedStub/NotDeclarationBoundary"
        }
        SplitRetainedStubRefusal::NotFileScope => "DirectivePairs/RetainedStub/NotFileScope",
        SplitRetainedStubRefusal::DifferentOpening => {
            "DirectivePairs/RetainedStub/DifferentOpening"
        }
        SplitRetainedStubRefusal::AfterDirective => "DirectivePairs/RetainedStub/AfterDirective",
        SplitRetainedStubRefusal::PrecedesFirstOpening(_) => {
            "DirectivePairs/RetainedStub/PrecedesFirstOpening"
        }
        SplitRetainedStubRefusal::ConflictingDeclaration(_) => {
            "DirectivePairs/RetainedStub/ConflictingDeclaration"
        }
    }
}

const fn directive_respelling(cause: SplitDirectiveRespellingConflict) -> &'static str {
    match cause {
        SplitDirectiveRespellingConflict::NotADirective(_) => "DirectiveRespelling/NotADirective",
        SplitDirectiveRespellingConflict::MacroWritten(_) => "DirectiveRespelling/MacroWritten",
        SplitDirectiveRespellingConflict::DuplicateDirective(_) => {
            "DirectiveRespelling/DuplicateDirective"
        }
        SplitDirectiveRespellingConflict::InferredRespelling(_) => {
            "DirectiveRespelling/InferredRespelling"
        }
        SplitDirectiveRespellingConflict::PairDirective(_) => "DirectiveRespelling/PairDirective",
        SplitDirectiveRespellingConflict::UnrespelledCopy(_) => {
            "DirectiveRespelling/UnrespelledCopy"
        }
        SplitDirectiveRespellingConflict::ForeignTarget(_) => "DirectiveRespelling/ForeignTarget",
        SplitDirectiveRespellingConflict::WrongTarget(_) => "DirectiveRespelling/WrongTarget",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::Path;

    use kiln_ast::DeclId;
    use kiln_ast::linkage::{LanguageLinkage, LanguageLinkageRecord};
    use kiln_pp::CondIx;
    use kiln_source::SourceManager;
    use kiln_source::symbol::Symbol;

    use super::*;
    use crate::placement::PlacementReason;

    /// One value per listed variant. The same list makes a match without a
    /// wildcard arm, so a variant missing from it does not compile.
    macro_rules! every_variant {
        ($ty:ident: $($variant:ident $(($($arg:expr),+))? $({$($field:ident: $value:expr),+})?),+ $(,)?) => {{
            let _exhaustive = |reason: &$ty| match reason {
                $($ty::$variant { .. } => (),)+
            };
            vec![$($ty::$variant $(($($arg),+))? $({$($field: $value),+})?),+]
        }};
    }

    /// Every reason with every nested cause; `n` selects the other payloads.
    fn requal_reasons(n: u32) -> Vec<RequalReason> {
        let decl = DeclId::new(n);
        let symbol = Symbol::from_index(n);
        let record = LanguageLinkageRecord {
            linkage: if n == 1 { LanguageLinkage::C } else { LanguageLinkage::Cxx },
            lexical_spec: None,
            linkage_spec: Some(decl),
            braceless: n == 1,
            all_redecls_c_linkage: n == 1,
        };
        let landings = every_variant!(LandingReason:
            NoRecord, Restored, Unrecorded, Stringized, StringizedUnknown, LengthObserved, Pasted,
            Dropped, Invoked, Directive, Empty, NoLandingRow, LandingDiffers,
            QualifierIsParameter, MacroRedefined, EarlierInExpansion,
        );
        let stubs = every_variant!(SplitRetainedStubRefusal:
            NoPair, Duplicate, WrongPath, InlineNamespace(decl), MacroSite, MacroName(symbol),
            NotDeclarationBoundary, NotFileScope, DifferentOpening, AfterDirective,
            PrecedesFirstOpening(decl), ConflictingDeclaration(decl),
        );
        let pairs = every_variant!(SplitDirectivePairConflict:
            Empty, DuplicateDirective(decl), DuplicateGuardId(decl), DifferentOpening(decl),
            OverlappingNominee(decl), RetainedStub(decl, stubs[0]),
        );
        let respellings = every_variant!(SplitDirectiveRespellingConflict:
            NotADirective(decl), MacroWritten(decl), DuplicateDirective(decl),
            InferredRespelling(decl), PairDirective(decl), UnrespelledCopy(decl),
            ForeignTarget(decl), WrongTarget(decl),
        );
        let unchanged = every_variant!(UnchangedDeclarator: CLanguageLinkage(record));
        let mut all = every_variant!(RequalReason:
            NotLeader, NoNameToken, InsideMacroInvocation, Landing(landings[0]), DependentName,
            DependentMemberQualifier, ObjectClassLookup, InjectedClassName, NotNamespaceMember, HiddenEntity,
            DeclaresTag, FindsMovedTag, DeclaratorId, FriendDeclares, FriendMemberDeclarator,
            KeptClassRedeclaration, MemberSpecialization, ConversionTypeLookup, DeclarativeRow,
            QualifierUnstable, SignatureUnstable, GccPortability, QualifierGlues,
            QualifierIsMacro(symbol), TriviaInExtent, UnsupportedForm, TrailingReturnForm,
            TrailingReturnLookup, DirectiveSite, DirectiveNomination, DirectivePairs(pairs[0]),
            DirectiveRespelling(respellings[0]), Forwarder, NoEvidence, Unchanged(unchanged[0]),
            LayoutNotRecorded,
        );
        // The first cause of each kind is in the list already.
        all.extend(landings[1..].iter().map(|&c| RequalReason::Landing(c)));
        all.extend(pairs[1..].iter().map(|&c| RequalReason::DirectivePairs(c)));
        all.extend(stubs[1..].iter().map(|&c| {
            RequalReason::DirectivePairs(SplitDirectivePairConflict::RetainedStub(decl, c))
        }));
        all.extend(respellings[1..].iter().map(|&c| RequalReason::DirectiveRespelling(c)));
        all.extend(unchanged[1..].iter().map(|&c| RequalReason::Unchanged(c)));
        all
    }

    fn placement_reasons(n: usize) -> Vec<PlacementReason> {
        let sm = SourceManager::new();
        let file = (0..=n)
            .map(|i| sm.add_virtual(&format!("f{i}"), String::new()).unwrap())
            .last()
            .unwrap();
        every_variant!(PlacementReason:
            NotInUnit, NotEditable, MultipleInstances, OutsideIncludeGuard, SkippedGroup,
            InsideMacroInvocation, InsideDirective, InsideComment, NotMemberBoundary,
            InsideLinkageOrExport, OpeningSpansFiles, UnknownText,
            ConditionalArmChangesScope {
                chain: CondIx::from_index(n), arm: CondIx::from_index(n + 1)
            },
            OuterNotEnclosing, ConditionalEntry { file: file }, SystemIncludesUserText, NoRecord,
        )
    }

    /// The names that spec/ast.md lists after `marker`, sorted.
    fn documented(marker: &str) -> Vec<String> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/ast.md");
        let spec = std::fs::read_to_string(path).unwrap();
        let (_, section) =
            spec.split_once("\n##### Names of the refusal reasons (WP-5441)\n").unwrap();
        let (_, list) = section.split_once(marker).unwrap();
        let (_, list) = list.split_once("```text\n").unwrap();
        let (list, _) = list.split_once("```").unwrap();
        let mut names: Vec<_> = list.split_whitespace().map(str::to_owned).collect();
        names.sort_unstable();
        names
    }

    fn sorted(names: &[&str]) -> Vec<String> {
        let mut names: Vec<_> = names.iter().map(|&n| n.to_owned()).collect();
        names.sort_unstable();
        names
    }

    // Keep the order of the two reason lists so swapping names breaks this test.
    #[test]
    fn each_reason_keeps_its_documented_name() {
        let expected_requal = [
            "NotLeader",
            "NoNameToken",
            "InsideMacroInvocation",
            "Landing/NoRecord",
            "DependentName",
            "DependentMemberQualifier",
            "ObjectClassLookup",
            "InjectedClassName",
            "NotNamespaceMember",
            "HiddenEntity",
            "DeclaresTag",
            "FindsMovedTag",
            "DeclaratorId",
            "FriendDeclares",
            "FriendMemberDeclarator",
            "KeptClassRedeclaration",
            "MemberSpecialization",
            "ConversionTypeLookup",
            "DeclarativeRow",
            "QualifierUnstable",
            "SignatureUnstable",
            "GccPortability",
            "QualifierGlues",
            "QualifierIsMacro",
            "TriviaInExtent",
            "UnsupportedForm",
            "TrailingReturnForm",
            "TrailingReturnLookup",
            "DirectiveSite",
            "DirectiveNomination",
            "DirectivePairs/Empty",
            "DirectiveRespelling/NotADirective",
            "Forwarder",
            "NoEvidence",
            "Unchanged/CLanguageLinkage",
            "LayoutNotRecorded",
            "Landing/Restored",
            "Landing/Unrecorded",
            "Landing/Stringized",
            "Landing/StringizedUnknown",
            "Landing/LengthObserved",
            "Landing/Pasted",
            "Landing/Dropped",
            "Landing/Invoked",
            "Landing/Directive",
            "Landing/Empty",
            "Landing/NoLandingRow",
            "Landing/LandingDiffers",
            "Landing/QualifierIsParameter",
            "Landing/MacroRedefined",
            "Landing/EarlierInExpansion",
            "DirectivePairs/DuplicateDirective",
            "DirectivePairs/DuplicateGuardId",
            "DirectivePairs/DifferentOpening",
            "DirectivePairs/OverlappingNominee",
            "DirectivePairs/RetainedStub/NoPair",
            "DirectivePairs/RetainedStub/Duplicate",
            "DirectivePairs/RetainedStub/WrongPath",
            "DirectivePairs/RetainedStub/InlineNamespace",
            "DirectivePairs/RetainedStub/MacroSite",
            "DirectivePairs/RetainedStub/MacroName",
            "DirectivePairs/RetainedStub/NotDeclarationBoundary",
            "DirectivePairs/RetainedStub/NotFileScope",
            "DirectivePairs/RetainedStub/DifferentOpening",
            "DirectivePairs/RetainedStub/AfterDirective",
            "DirectivePairs/RetainedStub/PrecedesFirstOpening",
            "DirectivePairs/RetainedStub/ConflictingDeclaration",
            "DirectiveRespelling/MacroWritten",
            "DirectiveRespelling/DuplicateDirective",
            "DirectiveRespelling/InferredRespelling",
            "DirectiveRespelling/PairDirective",
            "DirectiveRespelling/UnrespelledCopy",
            "DirectiveRespelling/ForeignTarget",
            "DirectiveRespelling/WrongTarget",
        ];
        let expected_placement = [
            "NotInUnit",
            "NotEditable",
            "MultipleInstances",
            "OutsideIncludeGuard",
            "SkippedGroup",
            "InsideMacroInvocation",
            "InsideDirective",
            "InsideComment",
            "NotMemberBoundary",
            "InsideLinkageOrExport",
            "OpeningSpansFiles",
            "UnknownText",
            "ConditionalArmChangesScope",
            "OuterNotEnclosing",
            "ConditionalEntry",
            "SystemIncludesUserText",
            "NoRecord",
        ];
        let names: Vec<_> = requal_reasons(1).into_iter().map(RequalReason::name).collect();
        assert_eq!(names, expected_requal);
        let names: Vec<_> = placement_reasons(1).into_iter().map(PlacementReason::name).collect();
        assert_eq!(names, expected_placement);
    }

    #[test]
    fn requal_names_are_distinct_and_documented() {
        let names: Vec<_> = requal_reasons(1).into_iter().map(RequalReason::name).collect();
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len(), "{names:?}");
        assert_eq!(sorted(&names), documented("Names of `RequalReason`:"));
    }

    #[test]
    fn requal_names_do_not_depend_on_payloads() {
        let (one, two) = (requal_reasons(1), requal_reasons(2));
        assert_eq!(one.len(), two.len());
        let mut with_payload = 0;
        for (a, b) in one.into_iter().zip(two) {
            assert_eq!(a.name(), b.name());
            with_payload += usize::from(a != b);
        }
        // QualifierIsMacro, Unchanged, 5 pair conflicts, 11 more stub
        // refusals (all name a directive) and 8 respelling conflicts.
        assert_eq!(with_payload, 26);
    }

    #[test]
    fn requal_names_give_the_nested_cause() {
        let decl = DeclId::new(1);
        let stub = SplitDirectivePairConflict::RetainedStub(decl, SplitRetainedStubRefusal::NoPair);
        for (reason, name) in [
            (RequalReason::NotLeader, "NotLeader"),
            (RequalReason::Landing(LandingReason::Pasted), "Landing/Pasted"),
            (RequalReason::DirectivePairs(stub), "DirectivePairs/RetainedStub/NoPair"),
            (
                RequalReason::DirectiveRespelling(SplitDirectiveRespellingConflict::WrongTarget(
                    decl,
                )),
                "DirectiveRespelling/WrongTarget",
            ),
        ] {
            assert_eq!(reason.name(), name);
        }
        let unchanged: Vec<_> = requal_reasons(1)
            .into_iter()
            .filter(|r| matches!(r, RequalReason::Unchanged(_)))
            .map(RequalReason::name)
            .collect();
        assert_eq!(unchanged, ["Unchanged/CLanguageLinkage"]);
    }

    #[test]
    fn placement_names_are_distinct_documented_and_payload_free() {
        let (one, two) = (placement_reasons(1), placement_reasons(2));
        let names: Vec<_> = one.iter().map(|r| r.name()).collect();
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len(), "{names:?}");
        assert_eq!(names, two.iter().map(|r| r.name()).collect::<Vec<_>>());
        assert_eq!(one.iter().zip(&two).filter(|(a, b)| a != b).count(), 2);
        assert_eq!(sorted(&names), documented("Names of `PlacementReason`:"));
    }
}
