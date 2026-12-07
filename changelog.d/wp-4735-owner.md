### Added (WP-4735)

- Add `RequalSession::projected_owner`, `RequalSession::projected_ref_owner`,
  `NamespaceLookupAt::projected_owner`, and `respell_admissible_projected` so
  downstream refactoring clients can query the projected semantic namespace
  (`NsRef::Real` / `NsRef::New`) of a declaration or written reference directly
  from a session's checked projection and certify respellings without manually
  constructing or guessing `NsRef::New` indices. Fails closed on split
  redeclarations, split templates/specializations, unqualified friends or
  block-scope `extern`s on the opposite side, multi-namespace `extern "C"`
  entities, ambiguous candidate sets, non-namespace members, and missing
  evidence (spec/ast.md §4.3.1).
