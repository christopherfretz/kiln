// [stmt.if]/2, [dcl.fct.default]/5 (WP-4516): Clang 19 marks the
// discarded default's callee used in the AST. At -O0 both oracle
// releases emit only discard_default_call.
inline int discarded_default_callee() { return 17; }
int with_default(int = discarded_default_callee());
void discard_default_call() {
    if constexpr (false) (void)with_default();
}
