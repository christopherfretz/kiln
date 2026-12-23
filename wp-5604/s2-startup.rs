//! The line `-fkiln-dump-startup-summary` prints (spec/ast.md §30.5).

use kiln_ast::static_init::StartupSummary;

/// The line of `s`, with its newline.
pub(crate) fn line(s: Option<StartupSummary>) -> String {
    let Some(s) = s else { return "startup-summary none\n".to_owned() };
    let n = s.counts;
    format!(
        "startup-summary instantiated_startup={} two_startup_actions={} forced_by={} \
         undecided={} undecided_instantiated={} undecided_by_cap={} cap_steps={} cap_memory={} \
         cap_list={} cap_work={} actions={} actions_instantiated={} variables={} instantiated={} \
         unevaluated={} evaluated={}\n",
        u8::from(s.instantiated_startup),
        u8::from(s.two_startup_actions),
        if s.forced_by_import { "import" } else { "none" },
        n.undecided,
        n.undecided_instantiated,
        n.caps.total(),
        n.caps.steps,
        n.caps.memory,
        n.caps.list,
        n.caps.work,
        n.actions,
        n.actions_instantiated,
        n.variables,
        n.instantiated,
        n.unevaluated,
        n.evaluated,
    )
}
