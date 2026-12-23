//! The line `-fkiln-dump-startup-summary` prints (spec/ast.md §25.7).

use kiln_ast::static_init::StartupSummary;

/// The line of `s`, with its newline.
pub(crate) fn line(s: Option<StartupSummary>) -> String {
    let Some(s) = s else { return "startup-summary none\n".to_owned() };
    let n = s.counts;
    format!(
        "startup-summary instantiated_startup={} two_startup_actions={} forced_by={} actions={} \
         actions_instantiated={} undecided={} undecided_instantiated={} variables={} \
         instantiated={}\n",
        u8::from(s.instantiated_startup),
        u8::from(s.two_startup_actions),
        if s.forced_by_import { "import" } else { "none" },
        n.actions,
        n.actions_instantiated,
        n.undecided,
        n.undecided_instantiated,
        n.variables,
        n.instantiated,
    )
}
